//! `cutokyo encryption`: lock history behind a passkey, opened 24 hours at a time.
use std::{
    io::{BufRead as _, IsTerminal as _},
    path::PathBuf,
};

use cutokyo_core::app::{Application, LockOwner, PASSKEY_MIN_CHARS, RuntimePaths, VaultStatus};
use cutokyo_domain::{ContractError, ErrorCode};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{CommandSuccess, cli_path, json_success};

/// Passkeys are prompted for, or read from stdin one per line when it is piped.
/// They are never accepted as arguments, which other programs can see.
#[derive(Debug, clap::Subcommand)]
pub(crate) enum EncryptionCommand {
    /// Show whether history is encrypted, and until when it is unlocked.
    Status,
    /// Encrypt history and default backups with a new passkey. Prints a recovery key.
    On,
    /// Unlock history for 24 hours with the passkey.
    Unlock {
        /// Unlock a backup made by another installation instead, to restore it.
        #[arg(long, value_name = "DIRECTORY")]
        backup: Option<PathBuf>,
    },
    /// Lock history now.
    Lock,
    /// Set a new passkey with the recovery key.
    Recover,
    /// Decrypt everything and go back to plain files.
    Off,
}

pub(crate) fn run(
    app: &Application,
    paths: &RuntimePaths,
    command: EncryptionCommand,
) -> Result<CommandSuccess, ContractError> {
    let data_dir = &paths.data_dir;
    match command {
        EncryptionCommand::Status => report("encryption.status", app.encryption_status(data_dir)?),
        EncryptionCommand::On => {
            let core = open(app, paths)?;
            let passkey = new_passkey()?;
            // Hooks and the search server run this copy; an older one knows no vault.
            cli_path(paths, true)?;
            let receipt = core.turn_on_encryption(passkey)?;
            let mut data = json!({
                "recovery_key": receipt.recovery_key,
                "next": "Save the recovery key in a password manager now. It is shown only once. Without it and the passkey, nobody can open your history.",
            });
            if receipt.plain_backups_elsewhere > 0 {
                data["plain_backups_left"] = json!(format!(
                    "{} outside the default folder; delete them or keep them safe",
                    receipt.plain_backups_elsewhere
                ));
            }
            if let Some(problem) = receipt.backup_problem {
                data["backup_problem"] =
                    json!(format!("some older backups are still plain: {problem}"));
            }
            json_success("encryption.on", &data)
        }
        EncryptionCommand::Unlock { backup } => {
            let directory = backup.as_ref().unwrap_or(data_dir);
            let status = app.unlock_encryption(directory, secret("Passkey: ")?)?;
            report("encryption.unlock", status)
        }
        EncryptionCommand::Lock => {
            app.lock_encryption(data_dir)?;
            report("encryption.lock", app.encryption_status(data_dir)?)
        }
        EncryptionCommand::Recover => {
            let recovery_key = secret("Recovery key: ")?;
            let status = app.recover_encryption(data_dir, recovery_key, new_passkey()?)?;
            report("encryption.recover", status)
        }
        EncryptionCommand::Off => {
            open(app, paths)?.turn_off_encryption()?;
            report("encryption.off", app.encryption_status(data_dir)?)
        }
    }
}

fn open(
    app: &Application,
    paths: &RuntimePaths,
) -> Result<cutokyo_core::app::LocalCore, ContractError> {
    app.open_local(
        &paths.database_file,
        &paths.spool_dir,
        LockOwner::current("cli", None)?,
    )
}

fn report(command: &'static str, status: VaultStatus) -> Result<CommandSuccess, ContractError> {
    json_success(command, &describe(status)?)
}

fn describe(status: VaultStatus) -> Result<Value, ContractError> {
    Ok(match status {
        VaultStatus::Off => json!({"state": "off"}),
        VaultStatus::Locked => json!({"state": "locked"}),
        VaultStatus::Unlocked { expires_at } => {
            let until = OffsetDateTime::from_unix_timestamp(expires_at)
                .ok()
                .and_then(|time| time.format(&Rfc3339).ok())
                .ok_or_else(|| ContractError::new(ErrorCode::Internal, "unlock time is invalid"))?;
            json!({"state": "unlocked", "unlocked_until": until})
        }
    })
}

fn new_passkey() -> Result<String, ContractError> {
    let passkey = secret(&format!(
        "New passkey ({PASSKEY_MIN_CHARS} characters or more): "
    ))?;
    if std::io::stdin().is_terminal() && secret("Repeat it: ")? != passkey {
        return Err(ContractError::new(
            ErrorCode::InvalidInput,
            "the two passkeys differ; nothing was changed",
        ));
    }
    Ok(passkey)
}

fn secret(prompt: &str) -> Result<String, ContractError> {
    let stdin = std::io::stdin();
    let read = if stdin.is_terminal() {
        rpassword::prompt_password(prompt)
    } else {
        let mut line = String::new();
        stdin
            .lock()
            .read_line(&mut line)
            .map(|_| line.trim_end_matches(['\r', '\n']).to_owned())
    };
    read.map_err(|_| ContractError::new(ErrorCode::InvalidInput, "could not read the passkey"))
}
