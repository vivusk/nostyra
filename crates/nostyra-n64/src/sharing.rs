//! RAM is in use by the CPU, the RSP and the devices here, and by the thread that draws for
//! the RDP. Everyone here asks for a place before touching it.

use std::ops::Range;
use std::time::Instant;

use crate::console::Console;
use crate::memory::{mark, pieces, PAGE, RAM};
use crate::rdp_helper::Helper;
use crate::who_draws::{Judge, Times};

impl Console {
    /// Has a thread draw for the RDP, or not. Everything happens just the same. Without a
    /// second processor nothing would be won, and in WebAssembly there are no threads.
    pub fn draw_on_a_thread(&mut self, on: bool) {
        self.dismiss_helper();
        self.rdp.resting = None;
        self.rdp.judge = Judge::new();
        if on && std::thread::available_parallelism().is_ok_and(|count| count.get() > 1) {
            self.rdp.helper = Helper::start();
        }
    }

    pub fn draws_on_a_thread(&self) -> bool {
        self.rdp.helper.is_some() || self.rdp.resting.is_some()
    }

    /// Has everything drawn here from now on.
    fn dismiss_helper(&mut self) -> Option<Helper> {
        self.recall_drawing();
        // Its pages are soon out of date.
        self.ram.marks.iter_mut().for_each(|marks| {
            *marks &= !mark::COPIED;
        });
        self.rdp.helper.take()
    }

    /// After every frame, which began then.
    pub(crate) fn choose_who_draws(&mut self, start: Instant) {
        let end = Instant::now();
        let last_end = self.rdp.frame_end.replace(end).unwrap_or(start);
        let helper = self.rdp.helper.as_mut();
        let (waited, drawing) = helper.map_or_else(Default::default, Helper::take_times);
        let uses_thread = self.rdp.judge.uses_thread(Times {
            pause: start - last_end,
            frame: end - start,
            waited,
            drawing,
        });
        if uses_thread != self.rdp.helper.is_some() {
            self.change_who_draws();
        }
    }

    pub(crate) fn change_who_draws(&mut self) {
        match self.rdp.resting.take() {
            None => {
                self.rdp.resting = self.dismiss_helper();
                // They would count for the first frame after its return.
                self.rdp.resting.as_mut().map(Helper::take_times);
            }
            helper => self.rdp.helper = helper,
        }
    }

    /// Waits until everything is drawn and in RAM.
    pub(crate) fn recall_drawing(&mut self) {
        if let Some(helper) = &mut self.rdp.helper {
            helper.recall(&mut self.rdp.pipeline, &mut self.ram);
        }
    }

    /// Makes the picture that is on the screen. The helper, if there is one, draws a half.
    pub(crate) fn draw_screen(&mut self) {
        let Some(screen) = self.vi.begin(self.cartridge.is_pal) else {
            return;
        };
        if let Some(helper) = &mut self.rdp.helper {
            helper.draw_screen(&screen, &mut self.vi, &mut self.ram);
        } else {
            self.vi.draw(&screen, 0..screen.place.height, &self.ram);
        }
    }

    /// Before up to eight bytes are read.
    #[inline(always)]
    pub(crate) fn before_read(&mut self, at: u32) {
        if self.ram.marks_at(at) & mark::AWAY != 0 {
            let at = at as usize % RAM;
            self.bring_back(at..at + 1);
        }
    }

    #[inline(always)]
    pub(crate) fn before_write(&mut self, at: u32) {
        if self.ram.marks_at(at) != 0 {
            let at = at as usize % RAM;
            self.change_marked(at..at + 1);
        }
    }

    pub(crate) fn before_reading(&mut self, at: usize, length: usize) {
        for piece in pieces(at, length) {
            if self.ram.marks[piece.start / PAGE] & mark::AWAY != 0 {
                self.bring_back(piece);
            }
        }
    }

    pub(crate) fn before_writing(&mut self, at: usize, length: usize) {
        for piece in pieces(at, length) {
            if self.ram.marks[piece.start / PAGE] != 0 {
                self.change_marked(piece);
            }
        }
    }

    #[inline(never)]
    fn bring_back(&mut self, bytes: Range<usize>) {
        if let Some(helper) = &mut self.rdp.helper {
            helper.bring_back(bytes, &mut self.ram);
        }
    }

    /// Some bytes on a page with a mark are about to change.
    #[inline(never)]
    fn change_marked(&mut self, bytes: Range<usize>) {
        let page = bytes.start / PAGE;
        if self.ram.marks[page] & mark::AWAY != 0 {
            self.bring_back(bytes.clone());
        }
        self.ram.marks[page] &= !mark::COPIED;
        if self.ram.marks[page] & mark::CODE != 0 {
            self.code.forget(bytes.start, bytes.len());
        }
    }
}
