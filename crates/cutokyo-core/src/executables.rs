//! Locates native harness executables and the Cutokyo CLI.
//!
//! Desktop apps started from Finder, the Start menu or a `.desktop` launcher do
//! not inherit the login shell's `PATH`. On macOS that `PATH` is only
//! `/usr/bin:/bin:/usr/sbin:/sbin`, so `claude`, `codex` and `opencode` look
//! uninstalled. After `PATH`, lookup tries the directories the official
//! installers and common package managers write to.

use std::{
    cmp::Ordering,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Resolves `name` on `PATH`, then in well-known per-user and package-manager
/// directories. Windows lookup honours `PATHEXT`, so `codex` finds `codex.cmd`.
#[must_use]
pub fn find(name: &str) -> Option<PathBuf> {
    if let Ok(path) = which::which(name) {
        return Some(path);
    }
    let extra = std::env::join_paths(fallback_directories()).ok()?;
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    which::which_in(name, Some(extra), cwd).ok()
}

/// Resolves a recorded executable: absolute paths as-is, bare names via [`find`].
#[must_use]
pub fn find_path(executable: &Path) -> Option<PathBuf> {
    if executable.is_absolute() {
        return executable.is_file().then(|| executable.to_path_buf());
    }
    find(executable.to_str()?)
}

/// Resolves the Cutokyo CLI that receives native hooks.
///
/// The CLI shipped beside the running executable wins over any other `cutokyo`
/// on `PATH`, so the desktop app and its bundled CLI always match.
#[must_use]
pub fn find_cutokyo_cli() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "cutokyo.exe"
    } else {
        "cutokyo"
    };
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(name)))
        .filter(|path| path.is_file())
        .or_else(|| find("cutokyo"))
}

/// The `cutokyo` command that agent hooks, resume and the search MCP entry run.
///
/// Agents keep this path after Cutokyo exits, but an executable's own path is
/// not stable on Linux and macOS: an `AppImage` runs from a temporary mount,
/// and macOS runs an unsigned download from a random App Translocation path or
/// wherever the user later moves it. There agents run `<data dir>/bin/cutokyo`
/// (see [`stable_cli`]), so the CLI and the desktop app register the same
/// command. Windows installs to a fixed per-user path and keeps `executable`,
/// which a running hook would lock against replacement anyway. Pure: nothing
/// is written, so previews and removals can name the command.
#[must_use]
pub fn stable_cli_path(executable: &Path, data_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        executable.to_path_buf()
    } else {
        data_dir.join("bin").join("cutokyo")
    }
}

/// Copies `executable`, a CLI of this release, to [`stable_cli_path`] and returns that
/// path. An identical copy is left alone, and so is one from a newer release: it may be
/// the only one that can read history a newer release migrated.
///
/// # Errors
/// Returns the I/O error when the copy cannot be read, written or renamed.
pub fn stable_cli(executable: &Path, data_dir: &Path) -> std::io::Result<PathBuf> {
    let path = stable_cli_path(executable, data_dir);
    if path == executable || compare_with_this_release(&path) == Some(Ordering::Greater) {
        return Ok(path);
    }
    refresh_stable_copy(executable, &path)
}

/// Replaces the copy agents run (see [`stable_cli`]) when it is from an older release than
/// `executable`, a CLI of this release. An update that replaces only the CLI would
/// otherwise leave hooks and the search server on the old one. Never creates the copy, and
/// leaves alone one whose version is unknown. Returns whether it was replaced.
///
/// # Errors
/// Returns the I/O error when the copy cannot be read, written or renamed.
pub fn refresh_older_cli(executable: &Path, data_dir: &Path) -> std::io::Result<bool> {
    let path = stable_cli_path(executable, data_dir);
    if path == executable || compare_with_this_release(&path) != Some(Ordering::Less) {
        return Ok(false);
    }
    refresh_stable_copy(executable, &path)?;
    Ok(true)
}

/// How the release of the CLI at `path` compares with this one, or `None` when it is
/// absent or does not say.
fn compare_with_this_release(path: &Path) -> Option<Ordering> {
    use crate::adapters::claude_code::{CommandRunner as _, SystemCommandRunner};
    if !path.is_file() {
        return None;
    }
    let output = SystemCommandRunner.run(path, &["--version"]).ok()?;
    if output.exit_code != Some(0) {
        return None;
    }
    let printed = std::str::from_utf8(&output.stdout).ok()?;
    let version = release_numbers(printed.trim().strip_prefix("cutokyo ")?)?;
    Some(version.cmp(&release_numbers(env!("CARGO_PKG_VERSION"))?))
}

/// `major.minor.patch`, without a pre-release or build suffix.
pub(crate) fn release_numbers(version: &str) -> Option<[u64; 3]> {
    let numbers = version.split(['-', '+']).next()?;
    let parts = numbers
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u64>>>()?;
    parts.try_into().ok()
}

/// Copies `source` to `destination` atomically unless it is already identical.
fn refresh_stable_copy(source: &Path, destination: &Path) -> std::io::Result<PathBuf> {
    let bytes = std::fs::read(source)?;
    if std::fs::read(destination).is_ok_and(|existing| existing == bytes) {
        return Ok(destination.to_path_buf());
    }
    let parent = destination
        .parent()
        .ok_or_else(|| std::io::Error::other("destination has no parent"))?;
    std::fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".cutokyo-cli.{}.tmp", uuid::Uuid::new_v4()));
    let result = std::fs::write(&temporary, &bytes).and_then(|()| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(&temporary, destination)
    });
    if result.is_err() {
        let _ignored = std::fs::remove_file(&temporary);
    }
    result.map(|()| destination.to_path_buf())
}

fn fallback_directories() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let mut directories = Vec::new();
    if let Some(home) = &home {
        for relative in [
            ".local/bin",
            ".claude/local",
            ".bun/bin",
            ".npm-global/bin",
            ".opencode/bin",
            ".volta/bin",
            ".cargo/bin",
        ] {
            directories.push(home.join(relative));
        }
    }
    #[cfg(windows)]
    for (variable, relative) in [
        ("APPDATA", "npm"),
        ("LOCALAPPDATA", "pnpm"),
        ("LOCALAPPDATA", "Programs\\claude"),
        ("LOCALAPPDATA", "agy\\bin"),
        ("LOCALAPPDATA", "Microsoft\\WinGet\\Links"),
        ("ProgramFiles", "nodejs"),
    ] {
        if let Some(base) = std::env::var_os(variable) {
            directories.push(Path::new(&base).join(relative));
        }
    }
    #[cfg(not(windows))]
    {
        directories.push(PathBuf::from("/opt/homebrew/bin"));
        directories.push(PathBuf::from("/usr/local/bin"));
        if let Some(home) = &home {
            directories.extend(nvm_node_bins(home));
        }
    }
    directories.retain(|directory| directory.is_dir());
    directories
}

/// npm global binaries installed under each nvm-managed Node version.
#[cfg(not(windows))]
fn nvm_node_bins(home: &Path) -> Vec<PathBuf> {
    let root = home.join(".nvm/versions/node");
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut bins = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path().join("bin")))
        .collect::<Vec<_>>();
    // Newest Node first, so a current install wins over an abandoned one.
    bins.sort_by(|left, right| right.cmp(left));
    bins
}

/// Human-readable program name for messages, without a private directory.
#[must_use]
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| OsString::from("program"), ToOwned::to_owned)
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_name_hides_the_directory() {
        assert_eq!(
            display_name(Path::new("/private/home/user/.local/bin/claude")),
            "claude"
        );
    }

    #[test]
    fn fallback_directories_only_lists_existing_directories() {
        assert!(
            fallback_directories()
                .iter()
                .all(|directory| directory.is_dir())
        );
    }

    #[test]
    fn release_numbers_compare_as_numbers() {
        assert!(release_numbers("0.10.0") > release_numbers("0.9.9"));
        assert_eq!(release_numbers("1.2.3-rc.1+build"), Some([1, 2, 3]));
        for unknown in ["", "1.2", "1.2.3.4", "1.x.3"] {
            assert_eq!(release_numbers(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn stable_cli_copy_refreshes_only_when_the_bundle_changes()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("mount/cutokyo");
        let destination = directory.path().join("data/bin/cutokyo");
        std::fs::create_dir_all(source.parent().ok_or("parent")?)?;
        std::fs::write(&source, b"v1")?;
        assert_eq!(refresh_stable_copy(&source, &destination)?, destination);
        assert_eq!(std::fs::read(&destination)?, b"v1");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                std::fs::metadata(&destination)?.permissions().mode() & 0o777,
                0o755
            );
        }
        let unchanged = std::fs::metadata(&destination)?.modified()?;
        refresh_stable_copy(&source, &destination)?;
        assert_eq!(std::fs::metadata(&destination)?.modified()?, unchanged);
        std::fs::write(&source, b"v2")?;
        refresh_stable_copy(&source, &destination)?;
        assert_eq!(std::fs::read(&destination)?, b"v2");
        assert_eq!(
            std::fs::read_dir(destination.parent().ok_or("parent")?)?.count(),
            1
        );
        Ok(())
    }
}
