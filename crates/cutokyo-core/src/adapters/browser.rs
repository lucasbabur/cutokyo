//! Opens a page in the person's default browser.
use std::io;

#[cfg(any(target_os = "macos", windows))]
pub(crate) fn open_page(address: &str) -> io::Result<()> {
    open::that_detached(address)
}

/// `open` leaves the `AppImage` environment in place, and a browser started with it would
/// load the libraries of the mount.
#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) fn open_page(address: &str) -> io::Result<()> {
    start_first(open::commands(address).into_iter().map(|mut command| {
        super::terminal::leave_appimage(&mut command);
        command
    }))
}

/// Starts the first launcher that works. One still running after a moment has handed the
/// page over: `xdg-open` may live as long as the browser it started.
#[cfg(not(any(target_os = "macos", windows)))]
fn start_first(commands: impl Iterator<Item = std::process::Command>) -> io::Result<()> {
    use std::{
        os::unix::process::CommandExt as _,
        process::Stdio,
        thread,
        time::{Duration, Instant},
    };
    for mut command in commands {
        let started = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn();
        let Ok(mut child) = started else { continue };
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            match child.try_wait()? {
                Some(status) if status.success() => return Ok(()),
                Some(_) => break,
                None if Instant::now() >= deadline => {
                    thread::spawn(move || child.wait());
                    return Ok(());
                }
                None => thread::sleep(Duration::from_millis(20)),
            }
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

#[cfg(all(test, not(any(target_os = "macos", windows))))]
mod tests {
    use std::process::Command;

    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn a_launcher_that_fails_gives_way_to_the_next() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let page = folder.path().join("page");
        let open = format!("echo opened >> '{}'", page.display());
        start_first(
            [
                Command::new("definitely-not-installed-cutokyo-test"),
                shell("exit 3"),
                shell(&open),
                shell(&open),
            ]
            .into_iter(),
        )?;
        assert_eq!(std::fs::read_to_string(page)?, "opened\n");
        assert!(start_first([shell("exit 3")].into_iter()).is_err());
        Ok(())
    }

    #[test]
    fn a_launcher_that_stays_open_does_not_hold_the_window() -> io::Result<()> {
        let started = std::time::Instant::now();
        start_first([shell("sleep 20")].into_iter())?;
        assert!(started.elapsed().as_secs() < 10);
        Ok(())
    }
}
