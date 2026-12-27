//! WiiConnect24, without any network: `/dev/net/kd/request` and `/dev/net/kd/time`. After
//! WiiBrew, the pages of the same names. Games that send messages stop its scheduler before
//! they save, and take it for damaged memory if that cannot be done.

use super::ios::{error, Call, Ios};
use crate::console::Console;

/// From 1970 to 2000, where the console's clock begins, in seconds.
const TO_2000: u64 = 946_684_800;

impl Ios {
    /// The scheduler and what it would send and fetch. It has nothing to do, so that
    /// everything goes well.
    pub fn messages(&mut self, console: &mut Console, call: &Call) -> i32 {
        match call.number {
            // Stop, try to stop, go on; sockets; save what came.
            1..=3 | 6..=9 | 0x0D | 0x1F..=0x22 | 0x28 => {
                console.give_words(call.wanted(0), &[0; 2]);
                0
            }
            other => {
                console.note(|| format!("WiiConnect24 question {other:X}"));
                error::INVALID
            }
        }
    }

    pub fn world_time(&mut self, console: &mut Console, call: &Call) -> i32 {
        match call.number {
            // The time, UTC. The console's own is all there is.
            0x14 => {
                let seconds = TO_2000 + u64::from(console.clock_seconds());
                let words = [0, (seconds >> 32) as u32, seconds as u32];
                console.give_words(call.wanted(0), &words);
                0
            }
            0x15 | 0x17 => {
                console.give_words(call.wanted(0), &[0]);
                0
            }
            // What it is ahead.
            0x18 => {
                console.give_words(call.wanted(0), &[0; 3]);
                0
            }
            _ => -9,
        }
    }
}
