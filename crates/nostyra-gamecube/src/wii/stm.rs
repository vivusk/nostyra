//! `/dev/stm`: the lamp of the drive, the buttons and the end. After WiiBrew, "/dev/stm".

use super::ios::{Call, Ios};
use crate::console::Console;

impl Ios {
    pub fn state(&mut self, console: &mut Console, call: &Call) -> i32 {
        match call.number {
            // The program does not want to hear of the buttons any more.
            0x3002 => {
                if let Some(order) = self.buttons.take() {
                    self.done.push((order, 0));
                }
            }
            0x2001 | 0x2003 => console.note(|| "the program turned the console off".into()),
            // Brightness of a picture that stands still, and the lamp.
            0x5001 | 0x6001 | 0x6002 => {}
            other => console.note(|| format!("state question {other:X}")),
        }
        0
    }
}
