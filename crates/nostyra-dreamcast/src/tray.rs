//! The user opens the drive, puts in another disc, and closes it.

use nostyra_core_kit::DiscDrive;

use crate::bus::{Bus, Event, CLOCK, NEVER};
use crate::console::Console;
use crate::gdrom::progress;
use crate::music::status;

/// Frontends open the drive, change the disc and close it within a moment. A game that looks
/// at the drive now and then would miss that, so it stays open for this long at least.
const CLOSING: u64 = CLOCK / 2;

/// Why a command came to nothing.
pub mod trouble {
    /// There is no disc, or it cannot be read.
    pub const NO_DISC: u32 = 2;
    /// The drive was open. It says that once, to whoever comes first.
    pub const WAS_OPEN: u32 = 6;
}

impl Bus {
    /// As the user sees it: a drive that is about to close is closed.
    pub fn is_tray_open(&self) -> bool {
        self.drive.discs.is_out && self.due[Event::Tray as usize] == NEVER
    }

    pub fn open_tray(&mut self) {
        self.due[Event::Tray as usize] = NEVER;
        self.drive.discs.is_out = true;
        self.stop_music(status::NONE);
        // The rest of a stream would come from the next disc.
        if self.drive.progress == progress::STREAMING {
            self.drive.progress = progress::FAILED;
            self.drive.results[0] = trouble::NO_DISC;
        }
    }

    pub fn close_tray(&mut self) {
        if self.is_tray_open() {
            self.schedule(Event::Tray, self.now + CLOSING);
        }
    }

    pub fn tray_event(&mut self) {
        self.drive.discs.is_out = false;
        self.drive.was_open = true;
        self.drive.is_refused = false;
    }

    /// Whether the drive has a disc for the program. If not, its command fails.
    pub fn finds_disc(&mut self) -> bool {
        let trouble = if self.drive.discs.disc().is_none() {
            trouble::NO_DISC
        } else if std::mem::take(&mut self.drive.was_open) {
            trouble::WAS_OPEN
        } else {
            return true;
        };
        self.drive.progress = progress::FAILED;
        self.drive.results[0] = trouble;
        false
    }
}

impl DiscDrive for Console {
    fn count(&self) -> usize {
        self.bus.drive.discs.list.len()
    }

    fn index(&self) -> usize {
        self.bus.drive.discs.current
    }

    fn select(&mut self, index: usize) -> bool {
        let can = self.bus.is_tray_open() && index < self.count();
        if can {
            self.bus.drive.discs.current = index;
        }
        can
    }

    fn is_open(&self) -> bool {
        self.bus.is_tray_open()
    }

    fn set_open(&mut self, open: bool) {
        if open {
            self.bus.open_tray();
        } else {
            self.bus.close_tray();
        }
    }

    fn label(&self, index: usize) -> Option<String> {
        self.bus.drive.discs.label(index)
    }
}

#[cfg(test)]
#[path = "tray_tests.rs"]
mod tests;
