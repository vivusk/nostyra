//! `/dev/es`: which titles there are and what they may do. After WiiBrew, "/dev/es".
//!
//! Only the disc's own title is there. Certificates and signatures are not looked at.

use super::ios::{word, Call, Ios};
use crate::console::Console;

const WRONG: i32 = -1017;
const NOT_THERE: i32 = -106;

/// A made-up console.
const DEVICE: u32 = 0x0400_0000;

/// What a program sees of a ticket.
fn ticket_view(ticket: &[u8]) -> Vec<u8> {
    let mut view = vec![0; 4];
    view.extend(ticket.get(0x1D0..).unwrap_or_default());
    view.resize(0xD8, 0);
    view
}

/// What a program sees of a title's description.
fn tmd_view(tmd: &[u8]) -> Vec<u8> {
    let part = |at: usize, bytes: usize| {
        let mut part = tmd.get(at..at + bytes).unwrap_or_default().to_vec();
        part.resize(bytes, 0);
        part
    };
    let count = u16::from_be_bytes([part(0x1DE, 2)[0], part(0x1DE, 2)[1]]);
    let mut view = part(0x180, 4);
    view.extend(part(0x184, 0x1A - 4 + 0x3E));
    view.extend(part(0x1DC, 4));
    for i in 0..usize::from(count).min(512) {
        view.extend(part(0x1E4 + i * 36, 16));
    }
    view
}

/// The folder in which a title keeps its files.
pub fn data_folder(title: u64) -> String {
    format!("/title/{:08x}/{:08x}/data", title >> 32, title as u32)
}

impl Ios {
    /// The folders are there before the program asks for them: Mario Kart Wii also wants to
    /// know how large the one with the title's own programs is.
    pub fn make_folders(&mut self) {
        let data = data_folder(self.title);
        let content = data.replace("/data", "/content");
        for folder in [data, content] {
            self.nand.make_all(&folder);
        }
    }

    pub fn titles(&mut self, console: &mut Console, call: &Call) -> i32 {
        let asked = console.bytes(call.given(0));
        let asked_title = u64::from(word(&asked, 0)) << 32 | u64::from(word(&asked, 4));
        // The drive's title is the one that runs.
        let running = self.partitions.get(self.drive.chosen.number as usize);
        let running = running.filter(|_| self.drive.chosen.there);
        let stored = running.filter(|_| asked_title == self.title);
        match call.number {
            0x07 => console.give_words(call.wanted(0), &[DEVICE]),
            0x08 => {
                console.note(|| format!("the program starts title {asked_title:016X}"));
                return WRONG;
            }
            // How many titles there are, and which.
            0x0C | 0x0E => console.give_words(call.wanted(0), &[1]),
            0x0D | 0x0F => {
                let title = [(self.title >> 32) as u32, self.title as u32];
                console.give_words(call.wanted(0), &title);
            }
            // Tickets of a title.
            0x12 => {
                let count = u32::from(stored.is_some());
                console.give_words(call.wanted(0), &[count]);
            }
            0x13 => match stored {
                Some(partition) => {
                    console.give(call.wanted(0), &ticket_view(&partition.ticket));
                }
                None => return NOT_THERE,
            },
            0x14 => match stored {
                Some(partition) => {
                    let bytes = tmd_view(&partition.tmd).len() as u32;
                    console.give_words(call.wanted(0), &[bytes]);
                }
                None => return NOT_THERE,
            },
            0x15 => match stored {
                Some(partition) => {
                    console.give(call.wanted(0), &tmd_view(&partition.tmd));
                }
                None => return NOT_THERE,
            },
            // How much of a trial was used.
            0x16 => console.give_words(call.wanted(1), &[0]),
            0x19 => {
                let tmd = console.bytes(call.given(0));
                console.give_words(call.wanted(0), &[tmd_view(&tmd).len() as u32]);
            }
            0x1A => {
                let tmd = console.bytes(call.given(0));
                console.give(call.wanted(0), &tmd_view(&tmd));
            }
            0x1B => match running {
                Some(partition) => {
                    let given = console.bytes(call.given(0));
                    let ticket = if given.is_empty() {
                        &partition.ticket
                    } else {
                        &given
                    };
                    console.give(call.wanted(0), &ticket_view(ticket));
                }
                None => return WRONG,
            },
            0x1D => {
                console.give(call.wanted(0), data_folder(asked_title).as_bytes());
            }
            0x20 => {
                let title = [(self.title >> 32) as u32, self.title as u32];
                console.give_words(call.wanted(0), &title);
            }
            0x21 => {}
            0x34 => match stored {
                Some(partition) => {
                    console.give_words(call.wanted(0), &[partition.tmd.len() as u32]);
                }
                None => return NOT_THERE,
            },
            0x35 => match stored {
                Some(partition) => {
                    console.give(call.wanted(0), &partition.tmd);
                }
                None => return NOT_THERE,
            },
            0x39 => match running {
                Some(partition) => {
                    console.give_words(call.wanted(0), &[partition.tmd.len() as u32]);
                }
                None => return WRONG,
            },
            0x3A => match running {
                Some(partition) => {
                    console.give(call.wanted(0), &partition.tmd);
                }
                None => return WRONG,
            },
            other => {
                console.note(|| format!("title question {other:X} {:X?}", call.given));
                return WRONG;
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_have_the_documented_sizes() {
        let mut tmd = vec![0; 0x1E4 + 3 * 36];
        tmd[0x1DF] = 3;
        tmd[0x1E4 + 36] = 7;
        let view = tmd_view(&tmd);
        assert_eq!(view.len(), 0x5C + 3 * 16);
        assert_eq!((view[0x5B - 2 + 2], view[0x5C + 16]), (3, 7));
        assert_eq!(ticket_view(&[1; 0x2A4]).len(), 0xD8);
    }
}
