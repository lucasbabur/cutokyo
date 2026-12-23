//! Reopens the window at the size it was closed with.

use std::path::Path;

use serde::{Deserialize, Serialize};

const FILE: &str = "window-size.json";

/// Logical pixels, so a size means the same on every display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowSize {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// `width` and `height` stay those of the window before it was maximized.
    pub(crate) maximized: bool,
}

impl WindowSize {
    /// The last saved size. A missing or damaged file means the default size.
    pub(crate) fn read(data_dir: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(data_dir.join(FILE)).ok()?).ok()
    }

    /// Saves next to the other desktop state, without creating the data directory.
    pub(crate) fn save(self, data_dir: &Path) -> Result<(), String> {
        if !data_dir.is_dir() || Self::read(data_dir) == Some(self) {
            return Ok(());
        }
        crate::service::write_private_json(&data_dir.join(FILE), &self)
    }

    /// This size, no smaller than `least` and no larger than `most`. The screen may be
    /// smaller than the one the size was saved on; `least` wins, as it does for the window.
    pub(crate) fn within(self, least: (u32, u32), most: (u32, u32)) -> (u32, u32) {
        (
            self.width.min(most.0).max(least.0),
            self.height.min(most.1).max(least.1),
        )
    }
}

/// Where a window of this length starts to sit in the middle of the screen, or at its
/// edge when it is longer than the screen.
pub(crate) fn centered(start: i32, room: u32, length: u32) -> i32 {
    start.saturating_add_unsigned(room.saturating_sub(length) / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: WindowSize = WindowSize {
        width: 1500,
        height: 950,
        maximized: false,
    };

    #[test]
    fn a_saved_size_is_read_back_and_a_damaged_file_means_the_default()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        assert_eq!(WindowSize::read(directory.path()), None);
        SIZE.save(directory.path())?;
        assert_eq!(WindowSize::read(directory.path()), Some(SIZE));
        std::fs::write(directory.path().join(FILE), b"{\"width\":-1}")?;
        assert_eq!(WindowSize::read(directory.path()), None);
        SIZE.save(directory.path())?;
        assert_eq!(WindowSize::read(directory.path()), Some(SIZE));
        Ok(())
    }

    #[test]
    fn saving_never_creates_the_data_directory() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let missing = directory.path().join("data");
        SIZE.save(&missing)?;
        assert!(!missing.exists());
        Ok(())
    }

    #[test]
    fn a_wide_window_is_centered_for_its_own_size() {
        assert_eq!(centered(0, 1440, 1396), 22);
        assert_eq!(centered(-1920, 1920, 1280), -1600);
        assert_eq!(centered(30, 870, 900), 30);
    }

    #[test]
    fn a_size_from_a_larger_screen_fits_this_one() {
        assert_eq!(SIZE.within((900, 700), (2000, 1200)), (1500, 950));
        assert_eq!(SIZE.within((900, 700), (1280, 800)), (1280, 800));
        assert_eq!(SIZE.within((900, 700), (800, 600)), (900, 700));
    }
}
