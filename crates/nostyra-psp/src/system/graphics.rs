//! The screen, and the queue of lists for the graphics engine.

use super::{errors, wait, Interrupt, Queued, Wait, LISTS};
use crate::clock::{LINE, NEVER, PICTURE, SECOND};
use crate::console::Console;
use crate::ge::{List, Stop};
use crate::memory::plain;
use crate::profile::Unit;
use crate::target::Target;
use crate::vram::{VRAM, VRAM_START};

// What PPSSPP says to a program of our own.
const NO_LIST: u32 = 0x8000_0100;
const NOT_RUNNING: u32 = 0x8000_0020;
const HAS_BEGUN: u32 = 0x8000_0021;
/// What `sceGeListSync` says of a list with another before it.
const WAITS: u32 = 1;
const BAD_MODE: u32 = 0x8000_0107;
/// The engine is never busy for longer than this, whatever a program or a damaged state says.
pub const MOST_WORK: u64 = 10 * SECOND;

/// Numbers for the reasons to stop, as a state has them.
mod stop {
    pub const NOTHING: u32 = 0;
    pub const FINISH: u32 = 1;
    pub const SIGNAL: u32 = 2;
}

impl Console {
    /// The gap between two pictures begins.
    pub fn begin_gap(&mut self) {
        let kernel = &mut self.kernel;
        kernel.gaps = kernel.gaps.wrapping_add(1);
        kernel.next_gap += PICTURE;
        kernel.frame = kernel.next_frame;
        kernel.has_new_pad = true;
        let handlers = kernel.gap_handlers;
        for (number, [entry, argument, is_on]) in handlers.into_iter().enumerate() {
            if is_on != 0 && entry != 0 {
                self.interrupt(Interrupt {
                    entry,
                    arguments: [number as u32, argument, 0],
                    alarm: 0,
                });
            }
        }
        for number in self.waiting(wait::GAP, 0, false) {
            let thread = &mut self.kernel.threads[number];
            thread.wait.wanted[0] = thread.wait.wanted[0].saturating_sub(1);
            if thread.wait.wanted[0] == 0 {
                self.wake(number, 0);
            }
        }
        for number in self.waiting(wait::PAD, 0, false) {
            let [to, count, is_negative, _] = self.kernel.threads[number].wait.wanted;
            self.write_pad(to, count, is_negative != 0);
            self.kernel.has_new_pad = false;
            self.wake(number, count.min(1));
        }
    }

    /// Gets the picture that is on the screen from video memory.
    pub fn show(&mut self) {
        let start = self.start_clock();
        let [address, wide, format] = self.kernel.frame;
        if address != 0 && plain(address) >= VRAM_START && plain(address) < 0x0800_0000 {
            let target = Target {
                place: address as usize & (VRAM - 1) & !15,
                stride: wide as usize & 0x7FC,
                format: format & 3,
                ..Target::default()
            };
            self.bus.ge.show(&target, 480, 272, &mut self.picture);
        } else if let Some(place) = crate::memory::in_ram(address, 512 * 272 * 4) {
            // Some programs show pictures from main memory.
            let dot = if format & 3 == 3 { 4 } else { 2 };
            for (row, line) in self.picture.as_chunks_mut::<480>().0.iter_mut().enumerate() {
                let start = place + row * wide as usize * dot;
                let bytes = self.memory.ram.get(start..start + 480 * dot);
                for (to, from) in line.iter_mut().zip(bytes.unwrap_or(&[]).chunks_exact(dot)) {
                    let color = from
                        .iter()
                        .rev()
                        .fold(0, |all, &byte| all << 8 | u32::from(byte));
                    *to = crate::texture::unpack(color, format);
                }
            }
        } else {
            self.picture.fill(0);
        }
        // From red in the lowest byte to blue there.
        for dot in self.picture.iter_mut() {
            *dot = dot.swap_bytes() >> 8;
        }
        self.show_dialogs();
        self.stop_clock(Unit::Show, start);
    }

    /// The time, without that for which the machine waited for drawings.
    fn start_clock(&self) -> f64 {
        self.bus.profile.now() - self.bus.ge.renderer.waited
    }

    fn stop_clock(&mut self, unit: Unit, start: f64) {
        self.bus.profile.time[unit as usize] += self.start_clock() - start;
    }

    /// The list that is next, or on its way.
    pub fn first_list(&self) -> Option<usize> {
        let lists = self.kernel.lists.iter().enumerate();
        lists
            .filter(|(_, queued)| queued.uid != 0 && !queued.is_done)
            .min_by_key(|(_, queued)| queued.order)
            .map(|(number, _)| number)
    }

    /// Lets the graphics engine work until it has to stop. What the program notices of that
    /// comes later, when it would have been done.
    pub fn run_lists(&mut self) {
        while self.kernel.drawn_at == NEVER {
            let Some(number) = self.first_list() else {
                return;
            };
            let start = self.start_clock();
            let mut list = self.kernel.lists[number].list;
            let mut memory = self.memory.parts();
            let (reason, time) = self.bus.ge.run(&mut memory, &mut list);
            if reason != Stop::Stall {
                self.bus.ge.end_pass();
            }
            self.stop_clock(Unit::Lists, start);
            self.kernel.lists[number].list = list;
            let uid = self.kernel.lists[number].uid;
            // It works on what the program has written so far while the program writes more.
            let time = self.kernel.busy_until.max(self.clock) + time;
            let time = time.min(self.clock + MOST_WORK);
            self.kernel.busy_until = time;
            self.kernel.stop = match reason {
                Stop::Stall => return,
                Stop::Signal(_, number) => [stop::SIGNAL, uid, number],
                Stop::Finish(number) => [stop::FINISH, uid, number],
                Stop::End | Stop::Lost => [stop::NOTHING, uid, 0],
            };
            self.kernel.drawn_at = time;
        }
    }

    /// The graphics engine has come to where it had to stop.
    pub fn stop_list(&mut self) {
        self.kernel.drawn_at = NEVER;
        let [reason, uid, number] = self.kernel.stop;
        let list = self.kernel.list(uid);
        if let Some(list) = list {
            let callback = list.callback;
            if reason != stop::SIGNAL {
                list.is_done = true;
            }
            let values = self
                .kernel
                .object(super::object::MODULE, callback)
                .map(|object| object.values);
            if let Some([signal, signal_argument, finish, finish_argument, ..]) = values {
                let (entry, argument) = match reason {
                    stop::SIGNAL => (signal, signal_argument),
                    stop::FINISH => (finish, finish_argument),
                    _ => (0, 0),
                };
                if entry != 0 {
                    self.interrupt(Interrupt {
                        entry,
                        arguments: [number, argument, 0],
                        alarm: 0,
                    });
                }
            }
        }
        self.run_lists();
        self.serve_drawing();
    }

    /// Wakes those who wait for lists that are done.
    pub fn serve_drawing(&mut self) {
        let threads = self.kernel.threads().iter();
        let mut lists: Vec<u32> = threads
            .filter(|thread| thread.wait.kind == wait::LIST)
            .map(|thread| thread.wait.object)
            .collect();
        lists.dedup();
        for uid in lists {
            self.serve(wait::LIST, uid);
        }
        self.serve(wait::DRAWING, 0);
    }

    fn enqueue(&mut self, at_head: bool) -> u32 {
        let [start, stall, callback] = [0, 1, 2].map(|i| self.a(i));
        // Lists that are done make room, the oldest first. Numbers begin again after some
        // minutes, and by then nothing may be left of a list that had the same.
        let newest = self.kernel.list_uid;
        let free = self.kernel.lists.iter().enumerate();
        let place = free
            .filter(|(_, list)| list.uid == 0 || list.is_done)
            .min_by_key(|(_, list)| match list.uid {
                0 => 0,
                uid => 0x1_0000 - (newest.wrapping_sub(uid) & 0xFFFF),
            })
            .map(|(number, _)| number);
        let Some(place) = place else {
            return errors::NO_MEMORY;
        };
        let kernel = &mut self.kernel;
        kernel.list_uid = (kernel.list_uid.wrapping_add(1) & 0xFFFF).max(1);
        let uid = 0x3500_0000 | kernel.list_uid;
        let order = &mut kernel.list_order[usize::from(at_head)];
        *order += if at_head { -1 } else { 1 };
        kernel.lists[place] = Queued {
            uid,
            list: List {
                at: plain(start),
                stall: plain(stall),
                ..List::default()
            },
            callback,
            order: *order,
            is_done: false,
        };
        self.run_lists();
        uid
    }

    /// The first list waits for the program to write more of it.
    pub fn is_stalled(&self) -> bool {
        self.first_list().is_some() && self.kernel.drawn_at == NEVER
    }

    /// 0 for a list that is done, 2 for one that is drawn, and 3 if it waits for more.
    pub fn list_state(&self, uid: u32) -> Option<u32> {
        let mut lists = self.kernel.lists.iter();
        let list = lists.find(|list| uid != 0 && list.uid == uid)?;
        Some(if list.is_done {
            0
        } else if self.first_list().map(|i| self.kernel.lists[i].uid) != Some(uid) {
            WAITS
        } else if self.kernel.drawn_at == NEVER {
            3
        } else {
            2
        })
    }
}

pub fn enqueue(c: &mut Console) -> u32 {
    c.enqueue(false)
}

pub fn enqueue_head(c: &mut Console) -> u32 {
    c.enqueue(true)
}

/// Takes away a list that has not begun. One that has begun stays, also if it waits for more.
pub fn dequeue(c: &mut Console) -> u32 {
    let uid = c.a(0);
    match c.list_state(uid) {
        None => return NO_LIST,
        Some(WAITS) => {}
        Some(_) => return HAS_BEGUN,
    }
    if let Some(list) = c.kernel.list(uid) {
        (list.uid, list.is_done) = (0, true);
    }
    c.serve_drawing();
    0
}

pub fn update_stall(c: &mut Console) -> u32 {
    let (uid, stall) = (c.a(0), c.a(1));
    let Some(list) = c.kernel.list(uid) else {
        return NO_LIST;
    };
    if list.is_done {
        return NOT_RUNNING;
    }
    list.list.stall = plain(stall);
    c.run_lists();
    0
}

pub fn sync_list(c: &mut Console) -> u32 {
    let (uid, how) = (c.a(0), c.a(1));
    let Some(state) = c.list_state(uid) else {
        return NO_LIST;
    };
    if how > 1 {
        return BAD_MODE;
    }
    if how == 1 || state == 0 {
        return state;
    }
    let with_callbacks = c.with_callbacks;
    c.sleep(Wait {
        kind: wait::LIST,
        object: uid,
        with_callbacks,
        ..Wait::default()
    })
}

pub fn sync_drawing(c: &mut Console) -> u32 {
    let is_done = c.first_list().is_none();
    if c.a(0) > 1 {
        return BAD_MODE;
    }
    if c.a(0) == 1 {
        return match (is_done, c.is_stalled()) {
            (true, _) => 0,
            (_, false) => 2,
            (_, true) => 3,
        };
    }
    if is_done {
        return 0;
    }
    let with_callbacks = c.with_callbacks;
    c.sleep(Wait {
        kind: wait::DRAWING,
        with_callbacks,
        ..Wait::default()
    })
}

pub fn break_lists(c: &mut Console) -> u32 {
    let Some(uid) = c.first_list().map(|i| c.kernel.lists[i].uid) else {
        return NOT_RUNNING;
    };
    if c.a(0) == 1 {
        c.kernel.lists = [Queued::default(); LISTS];
        c.kernel.drawn_at = NEVER;
        c.kernel.busy_until = 0;
        c.serve_drawing();
    }
    uid
}

pub fn go_on(c: &mut Console) -> u32 {
    c.run_lists();
    0
}

/// The functions that hear of messages in lists.
pub fn set_callback(c: &mut Console) -> u32 {
    let from = c.a(0);
    let values = [0, 1, 2, 3].map(|i| c.read_word(from.wrapping_add(4 * i)));
    let [a, b, d, e] = values;
    let uid = c
        .kernel
        .add(super::object::MODULE, [0; 32], [a, b, d, e, 0, 0]);
    uid.unwrap_or(errors::NO_MEMORY)
}

pub fn unset_callback(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.kernel.remove(super::object::MODULE, uid);
    0
}

pub fn memory_address(_: &mut Console) -> u32 {
    VRAM_START
}

pub fn memory_size(_: &mut Console) -> u32 {
    VRAM as u32
}

pub fn command(c: &mut Console) -> u32 {
    let command = c.a(0) & 0xFF;
    command << 24 | c.bus.ge.state.get(command as usize)
}

// The screen.

pub fn set_mode(_: &mut Console) -> u32 {
    0
}

pub fn set_frame(c: &mut Console) -> u32 {
    let [address, wide, format, sync] = [0, 1, 2, 3].map(|i| c.a(i));
    c.kernel.next_frame = [address, wide, format];
    if sync == 0 {
        c.kernel.frame = c.kernel.next_frame;
    }
    0
}

pub fn get_frame(c: &mut Console) -> u32 {
    let to = [0, 1, 2].map(|i| c.a(i));
    let frame = if c.a(3) == 0 {
        c.kernel.frame
    } else {
        c.kernel.next_frame
    };
    for (to, value) in to.into_iter().zip(frame) {
        if to != 0 {
            c.write_word(to, value);
        }
    }
    0
}

fn wait_gaps(c: &mut Console, count: u32) -> u32 {
    let with_callbacks = c.with_callbacks;
    c.sleep(Wait {
        kind: wait::GAP,
        wanted: [count.max(1), 0, 0, 0],
        with_callbacks,
        ..Wait::default()
    })
}

fn is_gap(c: &Console) -> bool {
    // The next one begins almost a whole picture from now.
    c.kernel.next_gap.saturating_sub(c.clock) > crate::clock::GAP * LINE
}

pub fn wait_gap(c: &mut Console) -> u32 {
    if is_gap(c) {
        return 1;
    }
    wait_gaps(c, 1)
}

pub fn wait_gap_start(c: &mut Console) -> u32 {
    wait_gaps(c, 1)
}

pub fn wait_many_gaps(c: &mut Console) -> u32 {
    wait_gaps(c, c.a(0))
}

pub fn count_gaps(c: &mut Console) -> u32 {
    c.kernel.gaps
}

pub fn in_gap(c: &mut Console) -> u32 {
    is_gap(c).into()
}

/// Lines since the start of this picture's gap.
fn line(c: &Console) -> u32 {
    ((PICTURE - (c.kernel.next_gap.saturating_sub(c.clock)).min(PICTURE)) / LINE) as u32
}

pub fn current_line(c: &mut Console) -> u32 {
    line(c)
}

pub fn count_lines(c: &mut Console) -> u32 {
    let lines = c.kernel.gaps.wrapping_mul(286).wrapping_add(line(c));
    lines.wrapping_add(super::settings::lines(c))
}

pub fn pictures_per_second(c: &mut Console) -> u32 {
    c.cpu.f[0] = 59.940_06_f32.to_bits();
    0
}
