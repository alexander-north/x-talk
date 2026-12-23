//! Remembers the size and place of the full and compact windows separately.
use crate::domain::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Physical pixels: outer position and inner size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layouts {
    #[serde(default)]
    pub compact: bool,
    #[serde(default)]
    pub full_window: Option<Layout>,
    #[serde(default)]
    pub compact_window: Option<Layout>,
}
impl Layout {
    /// The title bar must be reachable: displays can be unplugged or rearranged while the
    /// other layout is in use.
    pub fn reachable(&self, screens: &[Screen]) -> bool {
        let span = |start: i32, length: u32, from: i32, size: u32| {
            let end = (i64::from(start) + i64::from(length)).min(i64::from(from) + i64::from(size));
            end - i64::from(start.max(from))
        };
        self.width > 0
            && self.height > 0
            && screens.iter().any(|s| {
                span(self.x, self.width, s.x, s.width) >= 120
                    && self.y >= s.y - 16
                    && span(self.y, 40, s.y, s.height) >= 24
            })
    }
}
impl Layouts {
    fn path(root: &Path) -> PathBuf {
        root.join("window-layouts.json")
    }
    /// `None` until a layout was saved, or if the file is unreadable; defaults then apply.
    pub fn load(root: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(Self::path(root)).ok()?).ok()
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        crate::storage::publish_journal(&Self::path(root), &serde_json::to_vec(self)?)
    }
    /// Store the window being left and return the saved one for the mode being entered.
    pub fn switch(&mut self, compact: bool, leaving: Option<Layout>) -> Option<Layout> {
        if self.compact != compact {
            let slot = if self.compact {
                &mut self.compact_window
            } else {
                &mut self.full_window
            };
            *slot = leaving.or(*slot);
        }
        self.compact = compact;
        if compact {
            self.compact_window
        } else {
            self.full_window
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FULL: Layout = Layout {
        x: 200,
        y: 90,
        width: 1400,
        height: 900,
        maximized: false,
    };
    const SMALL: Layout = Layout {
        x: 1500,
        y: 40,
        width: 440,
        height: 400,
        maximized: false,
    };
    #[test]
    fn each_mode_keeps_its_own_window_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Layouts::load(dir.path()), None);
        let mut layouts = Layouts::default();
        assert_eq!(layouts.switch(true, Some(FULL)), None);
        layouts.save(dir.path()).unwrap();
        let mut layouts = Layouts::load(dir.path()).unwrap();
        assert!(layouts.compact);
        assert_eq!(layouts.switch(false, Some(SMALL)), Some(FULL));
        assert_eq!(layouts.switch(true, None), Some(SMALL));
        assert_eq!(layouts.full_window, Some(FULL));
        // Asking for the current mode again must not overwrite the other window.
        assert_eq!(layouts.switch(true, Some(FULL)), Some(SMALL));
        std::fs::write(Layouts::path(dir.path()), b"{broken").unwrap();
        assert_eq!(Layouts::load(dir.path()), None);
    }
    #[test]
    fn a_window_on_a_missing_display_is_not_restored() {
        let main = Screen {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let left = Screen { x: -1920, ..main };
        assert!(FULL.reachable(&[main]));
        let elsewhere = Layout { x: -1800, ..FULL };
        assert!(elsewhere.reachable(&[main, left]));
        assert!(!elsewhere.reachable(&[main]));
        assert!(!Layout { y: 1075, ..FULL }.reachable(&[main]));
        assert!(!Layout { y: -300, ..FULL }.reachable(&[main]));
        // Maximized and snapped windows sit a few pixels outside the display.
        assert!(Layout {
            x: -8,
            y: -8,
            ..FULL
        }
        .reachable(&[main]));
        assert!(!FULL.reachable(&[]));
    }
}
