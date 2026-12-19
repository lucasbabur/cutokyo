//! Optional encryption at rest: one private key, opened by a passkey or a
//! recovery key, usable for 24 hours after each unlock.
//!
//! The public half stays readable, so capture can seal new records while the
//! vault is locked. Nobody holding only that half can read them back.

use std::{
    fs,
    path::{Path, PathBuf},
    str::FromStr as _,
};

use age::{
    secrecy::{ExposeSecret as _, SecretString},
    x25519,
};
use cutokyo_domain::{ContractError, ErrorCode, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use zeroize::{Zeroize as _, Zeroizing};

use crate::config::write_private_file;

/// How long one unlock lasts.
pub const UNLOCK_SECONDS: i64 = 24 * 60 * 60;
/// Shortest accepted passkey, in characters.
pub const PASSKEY_MIN_CHARS: usize = 8;

/// Name of the vault file, next to the history or backup it protects.
pub const VAULT_FILE: &str = "cutokyo-vault.json";
const VAULT_VERSION: u32 = 1;
/// What every reader of a locked history is told. Fixed text, so it is safe to show agents.
pub(crate) const LOCKED_MESSAGE: &str = "history is locked; unlock Cutokyo with your passkey";
/// scrypt cost as a power of two: 256 MiB for each guess. Fixed, because a cost tuned
/// to a fast machine can be refused as excessive on a slower one.
const PASSKEY_WORK_FACTOR: u8 = 18;
const DATABASE_KEY_CONTEXT: &[u8] = b"cutokyo database key v1";

/// Whether history is encrypted and, if so, readable now.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum VaultStatus {
    /// Encryption was never turned on.
    Off,
    /// Encrypted, and nothing can be read until the next unlock.
    Locked,
    /// Encrypted and readable until this Unix time.
    Unlocked {
        /// Unix second at which the vault locks again.
        expires_at: i64,
    },
}

/// On-disk vault. Holds nothing that opens it without a passkey or recovery key.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct VaultFile {
    version: u32,
    recipient: String,
    sealed_by_passkey: String,
    sealed_by_recovery_key: String,
}

/// The private key while unlocked. Never written to the data directory.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Session {
    identity: String,
    expires_at: i64,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.identity.zeroize();
    }
}

/// Encryption state of one data directory.
#[derive(Clone, Debug)]
pub struct Vault {
    file: PathBuf,
}

impl Vault {
    /// Names the vault of `data_dir` without touching the disk.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self {
            file: data_dir.join(VAULT_FILE),
        }
    }

    /// Finds the vault that protects `path`: the closest one in its own directory
    /// or above. A backup carries a copy, so it can be opened on another machine.
    #[must_use]
    pub fn protecting(path: &Path) -> Option<Self> {
        path.ancestors()
            .skip(1)
            .map(Self::new)
            .find(|vault| fs::symlink_metadata(&vault.file).is_ok())
    }

    /// Puts a copy of the vault into a backup directory.
    ///
    /// # Errors
    ///
    /// Reports a missing or damaged vault and write failures.
    pub fn copy_into(&self, directory: &Path) -> Result<()> {
        Self::new(directory).write(&self.require()?)
    }

    /// Creates the key pair and returns the recovery key, which is shown once and
    /// stored nowhere. The vault starts unlocked.
    ///
    /// # Errors
    ///
    /// Refuses a short passkey and an existing vault, and reports write failures.
    pub fn create(&self, passkey: &SecretString, now: i64) -> Result<SecretString> {
        require_passkey(passkey)?;
        if self.read()?.is_some() {
            return Err(ContractError::new(
                ErrorCode::InvalidInput,
                "encryption is already on",
            ));
        }
        let identity = x25519::Identity::generate();
        let recovery = x25519::Identity::generate();
        let secret = identity.to_string();
        self.write(&VaultFile {
            version: VAULT_VERSION,
            recipient: identity.to_public().to_string(),
            sealed_by_passkey: seal_text(&passkey_recipient(passkey), &secret)?,
            sealed_by_recovery_key: seal_text(&recovery.to_public(), &secret)?,
        })?;
        start_session(&identity, now)?;
        Ok(recovery.to_string())
    }

    /// Opens the vault for [`UNLOCK_SECONDS`] with the passkey.
    ///
    /// # Errors
    ///
    /// Refuses a wrong passkey, and a vault that does not exist.
    pub fn unlock(&self, passkey: &SecretString, now: i64) -> Result<VaultStatus> {
        let identity = open_identity(
            &passkey_identity(passkey),
            &self.require()?.sealed_by_passkey,
            "the passkey is not correct",
        )?;
        start_session(&identity, now)
    }

    /// Replaces a forgotten passkey using the recovery key, and unlocks.
    ///
    /// # Errors
    ///
    /// Refuses a wrong recovery key and a short passkey; the old passkey then
    /// keeps working.
    pub fn recover(
        &self,
        recovery_key: &SecretString,
        new_passkey: &SecretString,
        now: i64,
    ) -> Result<VaultStatus> {
        const WRONG: &str = "the recovery key is not correct";
        require_passkey(new_passkey)?;
        let mut vault = self.require()?;
        let recovery = x25519::Identity::from_str(recovery_key.expose_secret().trim())
            .map_err(|_| ContractError::new(ErrorCode::InvalidInput, WRONG))?;
        let identity = open_identity(&recovery, &vault.sealed_by_recovery_key, WRONG)?;
        vault.sealed_by_passkey =
            seal_text(&passkey_recipient(new_passkey), &identity.to_string())?;
        self.write(&vault)?;
        start_session(&identity, now)
    }

    /// Forgets the private key now instead of waiting for the 24 hours.
    ///
    /// # Errors
    ///
    /// Reports a key that could not be removed, since history then stays readable.
    pub fn lock(&self) -> Result<()> {
        match self.read()? {
            Some(vault) => session::remove(&vault.recipient),
            None => Ok(()),
        }
    }

    /// Reports the state at `now`. An expired key is removed on the way.
    ///
    /// # Errors
    ///
    /// Reports an unreadable vault rather than calling it off.
    pub fn status(&self, now: i64) -> Result<VaultStatus> {
        let Some(vault) = self.read()? else {
            return Ok(VaultStatus::Off);
        };
        Ok(match live_session(&vault, now)? {
            Some(session) => VaultStatus::Unlocked {
                expires_at: session.expires_at,
            },
            None => VaultStatus::Locked,
        })
    }

    /// Returns the `SQLCipher` raw key, or `None` when encryption is off.
    ///
    /// # Errors
    ///
    /// Refuses while locked.
    pub fn database_key(&self, now: i64) -> Result<Option<Zeroizing<String>>> {
        let Some(vault) = self.read()? else {
            return Ok(None);
        };
        let session = live_session(&vault, now)?.ok_or_else(locked)?;
        let digest = Zeroizing::new(<[u8; 32]>::from(
            Sha256::new()
                .chain_update(DATABASE_KEY_CONTEXT)
                .chain_update(session.identity.as_bytes())
                .finalize(),
        ));
        let mut key = Zeroizing::new(String::with_capacity(67));
        key.push_str("x'");
        for byte in digest.iter() {
            for nibble in [byte >> 4, byte & 0xf] {
                key.push(char::from(b"0123456789abcdef"[usize::from(nibble)]));
            }
        }
        key.push('\'');
        Ok(Some(key))
    }

    /// Encrypts one text record so that only an unlocked vault can read it. Works
    /// while locked; returns `None` when encryption is off.
    ///
    /// # Errors
    ///
    /// Reports a damaged vault, so callers never fall back to plain text silently.
    pub fn seal(&self, plain: &[u8]) -> Result<Option<String>> {
        let Some(vault) = self.read()? else {
            return Ok(None);
        };
        let recipient = x25519::Recipient::from_str(&vault.recipient).map_err(|_| damaged())?;
        age::encrypt_and_armor(&recipient, plain)
            .map(Some)
            .map_err(|_| ContractError::new(ErrorCode::Internal, "could not encrypt a record"))
    }

    /// Reads a record written by [`Self::seal`].
    ///
    /// # Errors
    ///
    /// Refuses while locked and when the record was changed or cut short.
    pub fn open_sealed(&self, sealed: &str, now: i64) -> Result<Zeroizing<Vec<u8>>> {
        let session = live_session(&self.require()?, now)?.ok_or_else(locked)?;
        let identity = x25519::Identity::from_str(&session.identity).map_err(|_| damaged())?;
        age::decrypt(&identity, sealed.as_bytes())
            .map(Zeroizing::new)
            .map_err(|_| {
                ContractError::new(
                    ErrorCode::InvalidContract,
                    "an encrypted record is damaged or belongs to another vault",
                )
            })
    }

    /// Deletes the vault once nothing is encrypted with it any more.
    ///
    /// # Errors
    ///
    /// Refuses while locked: an unopened vault may still guard history.
    pub fn remove(&self, now: i64) -> Result<()> {
        let vault = self.require()?;
        live_session(&vault, now)?.ok_or_else(locked)?;
        fs::remove_file(&self.file).map_err(|error| io("remove the vault", &error))?;
        session::remove(&vault.recipient)
    }

    fn require(&self) -> Result<VaultFile> {
        self.read()?
            .ok_or_else(|| ContractError::new(ErrorCode::NotFound, "encryption is off"))
    }

    fn read(&self) -> Result<Option<VaultFile>> {
        let bytes = match fs::read(&self.file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io("read the vault", &error)),
        };
        let vault: VaultFile = serde_json::from_slice(&bytes).map_err(|_| damaged())?;
        if vault.version != VAULT_VERSION {
            return Err(ContractError::new(
                ErrorCode::InvalidContract,
                "the vault was made by a newer Cutokyo; upgrade to open it",
            ));
        }
        Ok(Some(vault))
    }

    fn write(&self, vault: &VaultFile) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(vault).map_err(|_| damaged())?;
        write_private_file(&self.file, &bytes)
    }
}

fn start_session(identity: &x25519::Identity, now: i64) -> Result<VaultStatus> {
    let expires_at = now.saturating_add(UNLOCK_SECONDS);
    let session = Session {
        identity: identity.to_string().expose_secret().to_owned(),
        expires_at,
    };
    let text = Zeroizing::new(serde_json::to_string(&session).map_err(|_| damaged())?);
    session::store(&identity.to_public().to_string(), &text)?;
    Ok(VaultStatus::Unlocked { expires_at })
}

fn live_session(vault: &VaultFile, now: i64) -> Result<Option<Session>> {
    let Some(text) = session::load(&vault.recipient)? else {
        return Ok(None);
    };
    let session: Session = serde_json::from_str(&text).map_err(|_| damaged())?;
    // A clock set far back must not stretch one unlock past its 24 hours.
    let left = session.expires_at.saturating_sub(now);
    if (1..=UNLOCK_SECONDS).contains(&left) {
        return Ok(Some(session));
    }
    session::remove(&vault.recipient)?;
    Ok(None)
}

fn passkey_recipient(passkey: &SecretString) -> age::scrypt::Recipient {
    let mut recipient = age::scrypt::Recipient::new(passkey.clone());
    recipient.set_work_factor(PASSKEY_WORK_FACTOR);
    recipient
}

fn passkey_identity(passkey: &SecretString) -> age::scrypt::Identity {
    let mut identity = age::scrypt::Identity::new(passkey.clone());
    identity.set_max_work_factor(PASSKEY_WORK_FACTOR);
    identity
}

fn require_passkey(passkey: &SecretString) -> Result<()> {
    if passkey.expose_secret().chars().count() < PASSKEY_MIN_CHARS {
        return Err(ContractError::new(
            ErrorCode::InvalidInput,
            format!("the passkey needs at least {PASSKEY_MIN_CHARS} characters"),
        ));
    }
    Ok(())
}

fn seal_text(recipient: &impl age::Recipient, secret: &SecretString) -> Result<String> {
    age::encrypt_and_armor(recipient, secret.expose_secret().as_bytes())
        .map_err(|_| ContractError::new(ErrorCode::Internal, "could not encrypt the vault key"))
}

fn open_identity(
    with: &impl age::Identity,
    sealed: &str,
    wrong: &'static str,
) -> Result<x25519::Identity> {
    let bytes = age::decrypt(with, sealed.as_bytes())
        .map(Zeroizing::new)
        .map_err(|_| ContractError::new(ErrorCode::InvalidInput, wrong))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| damaged())?;
    x25519::Identity::from_str(text).map_err(|_| damaged())
}

fn locked() -> ContractError {
    ContractError::new(ErrorCode::CapabilityUnavailable, LOCKED_MESSAGE)
}

fn damaged() -> ContractError {
    ContractError::new(
        ErrorCode::InvalidContract,
        "the vault file is damaged; restore cutokyo-vault.json from a backup",
    )
}

fn io(action: &str, error: &std::io::Error) -> ContractError {
    ContractError::new(ErrorCode::Internal, format!("could not {action}: {error}"))
}

/// Linux keeps the unlocked key in the login session's memory-backed directory:
/// it never reaches a disk and is gone after logout or reboot.
#[cfg(target_os = "linux")]
mod session {
    use super::{Path, PathBuf, Result, Zeroizing, fs, io, write_private_file};
    use cutokyo_domain::{ContractError, ErrorCode};

    fn path(recipient: &str) -> Result<PathBuf> {
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|directory| directory.is_absolute() && Path::is_dir(directory))
            .map(|directory| directory.join("cutokyo").join(recipient))
            .ok_or_else(|| {
                ContractError::new(
                    ErrorCode::CapabilityUnavailable,
                    "XDG_RUNTIME_DIR is missing, so the unlocked key has no memory-only place to live",
                )
            })
    }

    pub(super) fn store(recipient: &str, text: &str) -> Result<()> {
        write_private_file(&path(recipient)?, text.as_bytes())
    }

    pub(super) fn load(recipient: &str) -> Result<Option<Zeroizing<String>>> {
        // Without a runtime directory nothing can be unlocked: that is locked.
        let Ok(path) = path(recipient) else {
            return Ok(None);
        };
        match fs::read_to_string(path) {
            Ok(text) => Ok(Some(Zeroizing::new(text))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io("read the unlocked key", &error)),
        }
    }

    pub(super) fn remove(recipient: &str) -> Result<()> {
        let Ok(path) = path(recipient) else {
            return Ok(());
        };
        match fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(io("remove the unlocked key", &error))
            }
            _ => Ok(()),
        }
    }
}

/// macOS keeps the unlocked key in the login keychain, through Apple's own tool. The
/// keychain asks for a password when one program reads what another stored, and the
/// desktop and the command line are two programs; this way both are the same one.
#[cfg(target_os = "macos")]
mod session {
    use super::{Result, Zeroizing};
    use cutokyo_domain::{ContractError, ErrorCode};
    use std::{
        io::Write as _,
        process::{Command, Output, Stdio},
    };

    const TOOL: &str = "/usr/bin/security";
    const SERVICE: &str = "dev.cutokyo.vault";
    /// Exit code of the tool for an item that does not exist.
    const NOT_FOUND: i32 = 44;

    fn unavailable() -> ContractError {
        ContractError::new(
            ErrorCode::CapabilityUnavailable,
            "the login keychain is unavailable; unlock it and try again",
        )
    }

    fn run(action: &str, recipient: &str, extra: &[&str]) -> Result<Output> {
        Command::new(TOOL)
            .args([action, "-s", SERVICE, "-a", recipient])
            .args(extra)
            .stdin(Stdio::null())
            .output()
            .map_err(|_| unavailable())
    }

    pub(super) fn store(recipient: &str, text: &str) -> Result<()> {
        // The key goes through stdin: arguments are visible to every user's `ps`.
        let mut command = Zeroizing::new(format!(
            "add-generic-password -U -s {SERVICE} -a {recipient} -X "
        ));
        for byte in text.bytes() {
            command.push_str(&format!("{byte:02x}"));
        }
        command.push('\n');
        let mut child = Command::new(TOOL)
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| unavailable())?;
        let written = child
            .stdin
            .take()
            .is_some_and(|mut stdin| stdin.write_all(command.as_bytes()).is_ok());
        let finished = child.wait().is_ok_and(|status| status.success());
        if written && finished && load(recipient)?.is_some_and(|stored| *stored == text) {
            Ok(())
        } else {
            Err(unavailable())
        }
    }

    pub(super) fn load(recipient: &str) -> Result<Option<Zeroizing<String>>> {
        let output = run("find-generic-password", recipient, &["-w"])?;
        if output.status.code() == Some(NOT_FOUND) {
            return Ok(None);
        }
        let text = Zeroizing::new(String::from_utf8(output.stdout).map_err(|_| unavailable())?);
        if output.status.success() {
            Ok(Some(Zeroizing::new(text.trim_end().to_owned())))
        } else {
            Err(unavailable())
        }
    }

    pub(super) fn remove(recipient: &str) -> Result<()> {
        let status = run("delete-generic-password", recipient, &[])?.status;
        if status.success() || status.code() == Some(NOT_FOUND) {
            Ok(())
        } else {
            Err(unavailable())
        }
    }
}

/// Windows keeps the unlocked key in its credential store.
#[cfg(target_os = "windows")]
mod session {
    use super::{Result, Zeroizing};
    use cutokyo_domain::{ContractError, ErrorCode};

    fn entry(recipient: &str) -> Result<keyring::Entry> {
        keyring::Entry::new("dev.cutokyo.vault", recipient).map_err(|_| unavailable())
    }

    fn unavailable() -> ContractError {
        ContractError::new(
            ErrorCode::CapabilityUnavailable,
            "the system credential store is unavailable",
        )
    }

    pub(super) fn store(recipient: &str, text: &str) -> Result<()> {
        entry(recipient)?
            .set_password(text)
            .map_err(|_| unavailable())
    }

    pub(super) fn load(recipient: &str) -> Result<Option<Zeroizing<String>>> {
        match entry(recipient)?.get_password() {
            Ok(text) => Ok(Some(Zeroizing::new(text))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(unavailable()),
        }
    }

    pub(super) fn remove(recipient: &str) -> Result<()> {
        match entry(recipient)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(unavailable()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    fn secret(text: &str) -> SecretString {
        SecretString::from(text.to_owned())
    }

    struct World {
        root: tempfile::TempDir,
        vault: Vault,
    }

    impl World {
        fn new() -> std::io::Result<Self> {
            let root = tempfile::tempdir()?;
            let vault = Vault::new(root.path());
            Ok(Self { root, vault })
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ignored = self.vault.lock();
        }
    }

    #[test]
    fn off_by_default_and_nothing_is_written() -> TestResult {
        let world = World::new()?;
        assert_eq!(world.vault.status(NOW)?, VaultStatus::Off);
        assert!(world.vault.database_key(NOW)?.is_none());
        assert!(world.vault.seal(b"plain")?.is_none());
        assert_eq!(fs::read_dir(world.root.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn one_unlock_lasts_24_hours_and_the_key_is_the_same_next_time() -> TestResult {
        let world = World::new()?;
        let passkey = secret("correct horse");
        world.vault.create(&passkey, NOW)?;
        let key = world.vault.database_key(NOW)?.ok_or("no key")?;
        assert_eq!(key.len(), 67);
        let end = NOW + UNLOCK_SECONDS;
        assert_eq!(
            world.vault.status(end - 1)?,
            VaultStatus::Unlocked { expires_at: end }
        );
        assert_eq!(world.vault.status(end)?, VaultStatus::Locked);
        // The expired key is gone, not just ignored.
        assert_eq!(world.vault.status(NOW)?, VaultStatus::Locked);
        assert!(world.vault.database_key(NOW).is_err());

        assert!(world.vault.unlock(&secret("wrong horse"), end).is_err());
        assert_eq!(world.vault.status(end)?, VaultStatus::Locked);
        world.vault.unlock(&passkey, end)?;
        assert_eq!(world.vault.database_key(end)?.ok_or("no key")?, key);
        Ok(())
    }

    #[test]
    fn a_clock_set_back_does_not_extend_an_unlock() -> TestResult {
        let world = World::new()?;
        world.vault.create(&secret("correct horse"), NOW)?;
        assert_eq!(world.vault.status(NOW - 60)?, VaultStatus::Locked);
        Ok(())
    }

    #[test]
    fn records_sealed_while_locked_open_after_unlocking() -> TestResult {
        let world = World::new()?;
        let passkey = secret("correct horse");
        world.vault.create(&passkey, NOW)?;
        world.vault.lock()?;
        let sealed = world.vault.seal(b"FLAMINGO")?.ok_or("not sealed")?;
        assert!(!sealed.contains("FLAMINGO"));
        assert!(world.vault.open_sealed(&sealed, NOW).is_err());
        world.vault.unlock(&passkey, NOW)?;
        assert_eq!(*world.vault.open_sealed(&sealed, NOW)?, b"FLAMINGO");
        let cut = &sealed[..sealed.len() - 40];
        assert!(world.vault.open_sealed(cut, NOW).is_err());
        Ok(())
    }

    #[test]
    fn the_recovery_key_replaces_a_forgotten_passkey() -> TestResult {
        let world = World::new()?;
        let recovery = world.vault.create(&secret("forgotten one"), NOW)?;
        let key = world.vault.database_key(NOW)?;
        world.vault.lock()?;
        let next = secret("remembered one");
        assert!(
            world
                .vault
                .recover(&secret("nonsense"), &next, NOW)
                .is_err()
        );
        world.vault.recover(&recovery, &next, NOW)?;
        assert_eq!(world.vault.database_key(NOW)?, key);
        assert!(world.vault.unlock(&secret("forgotten one"), NOW).is_err());
        world.vault.unlock(&next, NOW)?;
        Ok(())
    }

    #[test]
    fn the_vault_file_holds_no_secret_and_a_locked_vault_cannot_be_removed() -> TestResult {
        let world = World::new()?;
        let passkey = secret("correct horse");
        let recovery = world.vault.create(&passkey, NOW)?;
        let stored = fs::read_to_string(world.root.path().join(VAULT_FILE))?;
        assert!(!stored.contains("AGE-SECRET-KEY"));
        assert!(!stored.contains(recovery.expose_secret()));
        assert!(!stored.contains("correct horse"));
        assert!(world.vault.create(&passkey, NOW).is_err());
        world.vault.lock()?;
        assert!(world.vault.remove(NOW).is_err());
        world.vault.unlock(&passkey, NOW)?;
        world.vault.remove(NOW)?;
        assert_eq!(world.vault.status(NOW)?, VaultStatus::Off);
        Ok(())
    }

    #[test]
    fn a_short_passkey_and_a_damaged_vault_are_refused() -> TestResult {
        let world = World::new()?;
        assert!(world.vault.create(&secret("short"), NOW).is_err());
        assert_eq!(world.vault.status(NOW)?, VaultStatus::Off);
        fs::write(world.root.path().join(VAULT_FILE), b"{}")?;
        // Never reported as off: callers would then write plain text.
        assert!(world.vault.status(NOW).is_err());
        assert!(world.vault.seal(b"plain").is_err());
        Ok(())
    }
}
