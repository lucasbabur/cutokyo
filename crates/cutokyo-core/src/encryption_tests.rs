//! Encryption as a user meets it: on, locked, unlocked, backed up, restored, off.

use std::{
    fs,
    path::{Path, PathBuf},
};

use cutokyo_domain::{
    CaptureChannel, Confidence, Coverage, CoverageState, ErrorCode, Harness, NativeIdentity,
    ObservationId, RawObservation, SourceProvenance, Timestamp,
};
use serde_json::json;

use crate::{
    app::{Application, LocalCore, LockOwner, SessionSearch, VaultStatus},
    vault::{VAULT_FILE, Vault},
};

type TestResult<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const PASSKEY: &str = "correct horse";

struct World {
    root: tempfile::TempDir,
    app: Application,
}

/// Windows refuses reads of these while history is open. Neither holds history: one is
/// the writer lock, the other `SQLite`'s index into its log.
const LOCKED_WHILE_OPEN: [&str; 2] = ["cutokyo.writer.lock", "cutokyo.db-shm"];

impl World {
    fn new() -> TestResult<Self> {
        Ok(Self {
            // The spool refuses symlinks, and the macOS temporary directory is behind one.
            root: tempfile::tempdir_in(dunce::canonicalize(std::env::temp_dir())?)?,
            app: Application::new(),
        })
    }

    fn dir(&self) -> PathBuf {
        self.root.path().join("data")
    }

    fn database(&self) -> PathBuf {
        self.dir().join("cutokyo.db")
    }

    fn core(&self) -> cutokyo_domain::Result<LocalCore> {
        self.app.open_local(
            self.database(),
            self.dir().join("spool"),
            LockOwner::current("encryption-test", None)?,
        )
    }

    fn capture(&self, word: &str) -> TestResult {
        self.app
            .open_capture(self.dir().join("spool"))?
            .capture(&observation(word)?)?;
        Ok(())
    }

    fn hits(&self, word: &str) -> TestResult<usize> {
        let found = self
            .app
            .open_read_only(self.database())?
            .search_sessions(&SessionSearch {
                text: Some(word.to_owned()),
                ..SessionSearch::default()
            })?;
        Ok(found.len())
    }

    /// Every file below the data directory that contains `word` in the clear.
    fn files_showing(&self, word: &str) -> TestResult<Vec<PathBuf>> {
        let mut showing = Vec::new();
        let mut waiting = vec![self.dir()];
        while let Some(directory) = waiting.pop() {
            for entry in fs::read_dir(directory)? {
                let path = entry?.path();
                if path.is_dir() {
                    waiting.push(path);
                } else if !LOCKED_WHILE_OPEN.iter().any(|name| path.ends_with(name))
                    && contains(&path, word)?
                {
                    showing.push(path);
                }
            }
        }
        Ok(showing)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ignored = self.app.lock_encryption(&self.dir());
    }
}

fn contains(path: &Path, word: &str) -> std::io::Result<bool> {
    let bytes = fs::read(path)?;
    Ok(bytes
        .windows(word.len())
        .any(|window| window == word.as_bytes()))
}

fn observation(word: &str) -> cutokyo_domain::Result<RawObservation> {
    let time = Timestamp::parse("2026-12-18T12:00:00Z")?;
    Ok(RawObservation {
        observation_id: ObservationId::parse(format!("obs:{word}"))?,
        harness: Harness::ClaudeCode,
        observed_at: time.clone(),
        kind: "event".to_owned(),
        source: SourceProvenance {
            channel: CaptureChannel::HookOrPlugin,
            captured_at: time,
            native: NativeIdentity {
                event_id: Some(format!("event:{word}")),
                resume_id: Some(format!("resume:{word}")),
                session_key: word.to_owned(),
                sequence: None,
            },
            parser_version: "encryption-test-1".to_owned(),
            confidence: Confidence::Observed,
            coverage: Coverage {
                state: CoverageState::Complete,
                scope: "synthetic encryption test".to_owned(),
                gaps: Vec::new(),
            },
        },
        payload: json!({"session_id": format!("session:{word}"), "title": word, "text": format!("history {word}")}),
    })
}

#[test]
fn a_locked_history_hides_everything_yet_keeps_recording() -> TestResult {
    let world = World::new()?;
    let core = world.core()?;
    world.capture("FLAMINGO")?;
    core.drain()?;
    let plain_backup = core.create_backup(None)?.path;
    world.capture("WAITING")?;
    assert!(!world.files_showing("FLAMINGO")?.is_empty());

    let receipt = core.turn_on_encryption(PASSKEY.to_owned())?;
    assert!(receipt.backup_problem.is_none());
    assert!(!plain_backup.exists());
    assert_eq!(core.list_backups()?.len(), 1);
    assert_eq!(world.files_showing("FLAMINGO")?, Vec::<PathBuf>::new());
    assert_eq!(world.files_showing("WAITING")?, Vec::<PathBuf>::new());
    // Unlocked, so it works as before.
    assert_eq!(world.hits("FLAMINGO")?, 1);
    assert_eq!(core.drain()?.inserted, 1);

    world.app.lock_encryption(&world.dir())?;
    let error = world.hits("FLAMINGO").err().ok_or("read while locked")?;
    assert!(error.to_string().contains("locked"), "{error}");
    // Even the process that already had history open can no longer read it.
    assert!(core.health().is_err());
    drop(core);
    assert!(world.core().is_err());
    world.capture("PELICAN")?;
    assert_eq!(world.files_showing("PELICAN")?, Vec::<PathBuf>::new());

    world
        .app
        .unlock_encryption(&world.dir(), PASSKEY.to_owned())?;
    let core = world.core()?;
    let report = core.drain()?;
    assert_eq!((report.inserted, report.quarantined), (1, 0));
    for word in ["FLAMINGO", "WAITING", "PELICAN"] {
        assert_eq!(world.hits(word)?, 1, "{word}");
        assert_eq!(world.files_showing(word)?, Vec::<PathBuf>::new());
    }
    Ok(())
}

#[test]
fn locking_during_a_drain_leaves_the_entry_waiting() -> TestResult {
    let world = World::new()?;
    let core = world.core()?;
    core.turn_on_encryption(PASSKEY.to_owned())?;
    world.capture("FIRST")?;
    world.capture("SECOND")?;
    let stopped = core.drain_in_batches(usize::MAX, 1, || {
        let _ignored = world.app.lock_encryption(&world.dir());
    });
    assert_eq!(
        stopped.err().map(|error| error.code),
        Some(ErrorCode::CapabilityUnavailable)
    );
    world
        .app
        .unlock_encryption(&world.dir(), PASSKEY.to_owned())?;
    let report = core.drain()?;
    assert_eq!((report.inserted, report.quarantined), (1, 0));
    Ok(())
}

#[test]
fn turning_it_off_returns_everything_to_plain_files() -> TestResult {
    let world = World::new()?;
    let core = world.core()?;
    world.capture("FLAMINGO")?;
    core.drain()?;
    core.turn_on_encryption(PASSKEY.to_owned())?;
    core.create_backup(None)?;
    world.capture("WAITING")?;

    world.app.lock_encryption(&world.dir())?;
    assert!(core.turn_off_encryption().is_err());
    world
        .app
        .unlock_encryption(&world.dir(), PASSKEY.to_owned())?;
    core.turn_off_encryption()?;

    assert_eq!(world.app.encryption_status(&world.dir())?, VaultStatus::Off);
    assert_eq!(core.drain()?.inserted, 1);
    assert_eq!((world.hits("FLAMINGO")?, world.hits("WAITING")?), (1, 1));
    let backup = core.list_backups()?.pop().ok_or("backup lost")?;
    assert!(contains(&backup.path.join("history.db"), "FLAMINGO")?);
    assert!(!backup.path.join(VAULT_FILE).exists());
    core.restore_backup(&core.preview_backup_restore(&backup.path)?)?;
    assert_eq!(world.hits("FLAMINGO")?, 1);
    assert!(core.turn_off_encryption().is_err());
    Ok(())
}

#[test]
fn an_interrupted_conversion_finishes_at_the_next_start() -> TestResult {
    let world = World::new()?;
    let core = world.core()?;
    world.capture("FLAMINGO")?;
    core.drain()?;
    drop(core);
    // The power went out right after the vault was written.
    Vault::new(&world.dir()).create(
        &age::secrecy::SecretString::from(PASSKEY.to_owned()),
        time::OffsetDateTime::now_utc().unix_timestamp(),
    )?;
    world.app.lock_encryption(&world.dir())?;
    assert!(world.hits("FLAMINGO").is_err());
    world
        .app
        .unlock_encryption(&world.dir(), PASSKEY.to_owned())?;
    assert_eq!(world.hits("FLAMINGO")?, 1);
    drop(world.core()?);
    assert_eq!(world.files_showing("FLAMINGO")?, Vec::<PathBuf>::new());
    assert_eq!(world.hits("FLAMINGO")?, 1);
    Ok(())
}

#[test]
fn a_backup_opens_on_another_machine_with_its_passkey() -> TestResult {
    let old = World::new()?;
    let core = old.core()?;
    old.capture("FLAMINGO")?;
    core.drain()?;
    core.turn_on_encryption(PASSKEY.to_owned())?;
    let carried = old.root.path().join("usb");
    core.create_backup(Some(&carried))?;
    old.app.lock_encryption(&old.dir())?;

    for encrypted in [false, true] {
        let new = World::new()?;
        let core = new.core()?;
        if encrypted {
            core.turn_on_encryption("another passkey".to_owned())?;
        }
        assert!(core.preview_backup_restore(&carried).is_err());
        new.app.unlock_encryption(&carried, PASSKEY.to_owned())?;
        core.restore_backup(&core.preview_backup_restore(&carried)?)?;
        new.app.lock_encryption(&carried)?;
        assert_eq!(new.hits("FLAMINGO")?, 1);
        assert_eq!(new.files_showing("FLAMINGO")?.is_empty(), encrypted);
    }
    Ok(())
}
