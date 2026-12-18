//! Encrypted databases: keys for every connection, and conversion both ways.
//!
//! A database is plain or encrypted as a whole, and its header says which. The
//! vault closest to the file holds the key.

use std::{
    fs::{self, File},
    io::Read as _,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use zeroize::Zeroizing;

use super::{
    CheckpointMode, ContractError, ErrorCode, Result, WriterStore, backup_manifest_path,
    checkpoint_connection, digest_file, history_fingerprint, integrity_check_connection, io_error,
    open_write_connection, publish_directory_noreplace, read_backup_manifest, remove_wal_sidecars,
    set_private_directory, set_private_file, sqlite_error, sync_directory, sync_file, sync_parent,
    unix_now, write_atomic_json,
};
use crate::vault::{Vault, VaultStatus};

const PLAIN_HEADER: &[u8; 16] = b"SQLite format 3\0";
const ENCRYPTED_SUFFIX: &str = "-encrypted";

type Key = Option<Zeroizing<String>>;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Contents {
    Empty,
    Plain,
    Encrypted,
}

fn contents(path: &Path) -> Result<Contents> {
    let mut header = Vec::with_capacity(PLAIN_HEADER.len());
    match File::open(path) {
        Ok(file) => file
            .take(16)
            .read_to_end(&mut header)
            .map_err(|error| io_error("read database header", &error))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => return Err(io_error("open database header", &error)),
    };
    Ok(if header.is_empty() {
        Contents::Empty
    } else if header == PLAIN_HEADER {
        Contents::Plain
    } else {
        Contents::Encrypted
    })
}

/// The key a new database at `path` gets, or `None` without a vault. Refuses
/// while the vault is locked.
fn vault_key(path: &Path) -> Result<Key> {
    Vault::protecting(path).map_or(Ok(None), |vault| vault.database_key(unix_now()?))
}

/// Whether the vault of `path` needs an unlock before anything can be read.
pub(super) fn is_locked(path: &Path) -> Result<bool> {
    Vault::protecting(path).map_or(Ok(false), |vault| {
        Ok(vault.status(unix_now()?)? == VaultStatus::Locked)
    })
}

/// The key that opens the database already at `path`.
fn database_key(path: &Path) -> Result<Key> {
    let key = vault_key(path)?;
    // Only an interrupted conversion leaves a plain database beside a vault.
    Ok(key.filter(|_| !matches!(contents(path), Ok(Contents::Plain))))
}

/// Keys a fresh connection. Must run before anything else touches it.
pub(super) fn unlock_connection(connection: &Connection, path: &Path) -> Result<()> {
    database_key(path)?.map_or(Ok(()), |key| {
        connection
            .pragma_update(None, "key", key.as_str())
            .map_err(|error| sqlite_error("unlock the database", &error))
    })
}

/// Copies a closed backup and the vault that opens it into a private directory.
pub(super) fn stage_backup(backup: &Path, staged: &Path) -> Result<()> {
    fs::copy(backup, staged).map_err(|error| io_error("stage backup bytes", &error))?;
    set_private_file(staged)?;
    match (Vault::protecting(backup), staged.parent()) {
        (Some(vault), Some(directory)) => vault.copy_into(directory),
        _ => Ok(()),
    }
}

/// Writes `source` to the new file `target` under `key`, then proves that the copy
/// opens and holds the same history.
fn export(source: &Path, target: &Path, key: &Key) -> Result<()> {
    let from = open_write_connection(source)?;
    let version: i64 = from
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|error| sqlite_error("read schema before conversion", &error))?;
    let target_text = target.to_str().ok_or_else(|| {
        ContractError::new(ErrorCode::InvalidInput, "data directory is not valid text")
    })?;
    let key_text = key.as_ref().map_or("", |key| key.as_str());
    from.execute(
        "ATTACH DATABASE ?1 AS converted KEY ?2",
        [target_text, key_text],
    )
    .and_then(|_| from.query_row("SELECT sqlcipher_export('converted')", [], |_| Ok(())))
    .and_then(|()| {
        from.execute_batch(&format!(
            "PRAGMA converted.user_version = {version}; DETACH DATABASE converted"
        ))
    })
    .map_err(|error| sqlite_error("convert the database", &error))?;
    set_private_file(target)?;

    let to = Connection::open(target)
        .map_err(|error| sqlite_error("open the converted database", &error))?;
    if let Some(key) = key {
        to.pragma_update(None, "key", key.as_str())
            .map_err(|error| sqlite_error("unlock the converted database", &error))?;
    }
    if integrity_check_connection(&to)? != "ok"
        || history_fingerprint(&to)? != history_fingerprint(&from)?
    {
        return Err(ContractError::new(
            ErrorCode::Unhealthy,
            "the converted database did not match; the original was kept",
        ));
    }
    // The journal mode lives in the file, and readers require it from the first open.
    to.pragma_update(None, "journal_mode", "WAL")
        .map_err(|error| sqlite_error("enable WAL on the converted database", &error))?;
    to.close()
        .map_err(|(_, error)| sqlite_error("close the converted database", &error))?;
    sync_file(target).map_err(|error| io_error("flush the converted database", &error))
}

/// Folds the write-ahead log into the file and proves that nobody else has it open.
fn close_for_replacement(path: &Path) -> Result<()> {
    const BUSY: &str =
        "another program is reading history; close other Cutokyo windows and agents, then retry";
    let connection = open_write_connection(path)?;
    let busy = |_| ContractError::new(ErrorCode::CapabilityUnavailable, BUSY);
    if checkpoint_connection(&connection, CheckpointMode::Truncate)?.busy != 0 {
        return Err(busy(rusqlite::Error::InvalidQuery));
    }
    let mode: String = connection
        .pragma_update_and_check(None, "journal_mode", "DELETE", |row| row.get(0))
        .map_err(busy)?;
    if !mode.eq_ignore_ascii_case("delete") {
        return Err(busy(rusqlite::Error::InvalidQuery));
    }
    connection
        .close()
        .map_err(|(_, error)| sqlite_error("close the database for conversion", &error))
}

/// Replaces the closed or exclusively owned database at `path` by its conversion.
fn convert_in_place(path: &Path, key: &Key) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| ContractError::new(ErrorCode::InvalidInput, "database has no directory"))?;
    let staging = tempfile::tempdir_in(parent)
        .map_err(|error| io_error("stage the converted database", &error))?;
    set_private_directory(staging.path())?;
    let converted = staging.path().join("converted.db");
    export(path, &converted, key)?;
    close_for_replacement(path)?;
    fs::rename(&converted, path)
        .map_err(|error| io_error("replace the database by its conversion", &error))?;
    remove_wal_sidecars(path)?;
    sync_parent(path)
}

impl WriterStore {
    /// Encrypts a database that an interrupted [`Self::encrypt`] left plain.
    pub(super) fn finish_encrypting(&self) -> Result<()> {
        let key = vault_key(&self.path)?;
        if key.is_some() && contents(&self.path)? == Contents::Plain {
            convert_in_place(&self.path, &key)?;
        }
        Ok(())
    }

    /// Encrypts history with the vault next to it.
    ///
    /// # Errors
    ///
    /// Keeps the plain database when anything fails before the verified swap.
    pub fn encrypt(&self) -> Result<()> {
        let _guard = self.write_guard()?;
        self.finish_encrypting()
    }

    /// Returns history to a plain database. The vault must be unlocked and is kept.
    ///
    /// # Errors
    ///
    /// Keeps the encrypted database when anything fails before the verified swap.
    pub fn decrypt(&self) -> Result<()> {
        let _guard = self.write_guard()?;
        if contents(&self.path)? == Contents::Encrypted {
            convert_in_place(&self.path, &None)?;
        }
        Ok(())
    }

    /// Converts the backups in the default location and returns how many plain
    /// copies remain elsewhere, where only the user should change files.
    ///
    /// # Errors
    ///
    /// Stops at the first backup that fails; it and the later ones stay as they were.
    pub fn convert_backups(&self, encrypt: bool) -> Result<u64> {
        let root = self.backup_root()?;
        let wanted = if encrypt {
            Contents::Encrypted
        } else {
            Contents::Plain
        };
        let mut elsewhere = 0;
        for backup in self.list_backups()? {
            if contents(&backup.path.join("history.db"))? == wanted {
                continue;
            }
            if backup.path.parent() == dunce::canonicalize(&root).ok().as_deref() {
                convert_backup(&backup.path, encrypt)?;
            } else {
                elsewhere += 1;
            }
        }
        Ok(elsewhere)
    }

    /// Gives a prepared restore candidate the live database's encryption: `SQLite`
    /// cannot copy pages between databases with different keys.
    pub(super) fn match_live_encryption(&self, candidate: &Path) -> Result<()> {
        let live = database_key(&self.path)?;
        if database_key(candidate)? != live {
            convert_in_place(candidate, &live)?;
        }
        // From here on the live vault protects the candidate, not the backup's copy.
        if let Some(directory) = candidate.parent() {
            match fs::remove_file(directory.join(crate::vault::VAULT_FILE)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(io_error("drop the staged vault copy", &error));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Publishes the converted backup under its own name, then removes the original.
fn convert_backup(backup: &Path, encrypt: bool) -> Result<()> {
    let (Some(parent), Some(name)) = (backup.parent(), backup.file_name()) else {
        return Ok(());
    };
    let name = name.to_string_lossy();
    let renamed: PathBuf = parent.join(if encrypt {
        format!("{name}{ENCRYPTED_SUFFIX}")
    } else {
        name.strip_suffix(ENCRYPTED_SUFFIX)
            .map_or_else(|| format!("{name}-decrypted"), str::to_owned)
    });
    let staging = tempfile::Builder::new()
        .prefix(".cutokyo-backup-")
        .tempdir_in(parent)
        .map_err(|error| io_error("stage converted backup", &error))?;
    set_private_directory(staging.path())?;
    let original = backup.join("history.db");
    let database = staging.path().join("history.db");
    let mut manifest = read_backup_manifest(&original)?;
    // Work on a copy: opening the published backup for writing would change it.
    let work = tempfile::tempdir_in(parent)
        .map_err(|error| io_error("stage backup conversion", &error))?;
    set_private_directory(work.path())?;
    let copy = work.path().join("history.db");
    stage_backup(&original, &copy)?;
    let key = if encrypt { vault_key(backup)? } else { None };
    export(&copy, &database, &key)?;
    if encrypt && let Some(vault) = Vault::protecting(backup) {
        vault.copy_into(staging.path())?;
    }
    (manifest.sha256, manifest.byte_length) = digest_file(&database)?;
    write_atomic_json(&backup_manifest_path(&database), &manifest)?;
    sync_directory(staging.path())?;
    publish_directory_noreplace(staging.path(), &renamed)?;
    fs::remove_dir_all(backup).map_err(|error| io_error("remove the original backup", &error))?;
    sync_parent(&renamed)
}
