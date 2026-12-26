//! Functions of the program that are called when threads come and go.

use super::threads::result;
use super::{errors, object, Interrupt};
use crate::console::Console;

pub const CREATED: u32 = 1;
pub const STARTED: u32 = 2;
pub const ENDED: u32 = 4;
pub const DELETED: u32 = 8;

/// In the place of a thread's number: all threads of the program.
const ALL: u32 = 0xFFFF_FFF0;

/// Places for calls that events of threads leave to the picture engine, timers and alarms:
/// a program that misses one of those may wait forever.
const FOR_OTHERS: usize = 16;

impl Console {
    /// Tells everybody who wants to know what happens to a thread. The values of a handler are
    /// its thread, the events, the function and its argument.
    pub fn tell_event(&mut self, event: u32, uid: u32) {
        for i in 0..self.kernel.objects().len() {
            let handler = &self.kernel.objects[i];
            let [thread, events, entry, argument, ..] = handler.values;
            let is_meant = handler.kind == object::EVENT_HANDLER
                && events & event != 0
                && (thread == ALL || thread == uid);
            if is_meant && self.interrupts_left() > FOR_OTHERS {
                self.interrupt(Interrupt {
                    entry,
                    arguments: [event, uid, argument],
                    alarm: 0,
                });
            }
        }
    }
}

pub fn register(c: &mut Console) -> u32 {
    let [thread, events, entry, argument] = [1, 2, 3, 4].map(|i| c.a(i));
    result((|| {
        if c.a(0) == 0 {
            return Err(errors::ERROR);
        }
        if thread == 0 && events != ENDED {
            return Err(errors::ILLEGAL_ATTRIBUTE);
        }
        if thread != ALL && (thread == 0 || c.thread(thread).is_none()) {
            return Err(errors::UNKNOWN_THREAD);
        }
        if events & !15 != 0 {
            return Err(errors::ILLEGAL_EVENTS);
        }
        let values = [thread, events, entry, argument];
        let uid = c.kernel.add(object::EVENT_HANDLER, c.name(c.a(0)), values);
        uid.ok_or(errors::NO_MEMORY)
    })())
}

pub fn release(c: &mut Console) -> u32 {
    let uid = c.a(0);
    c.kernel
        .remove(object::EVENT_HANDLER, uid)
        .map_or(errors::UNKNOWN_EVENT_HANDLER, |_| 0)
}

pub fn refer(c: &mut Console) -> u32 {
    let uid = c.a(0);
    let Some(handler) = c.kernel.object(object::EVENT_HANDLER, uid).copied() else {
        return errors::UNKNOWN_EVENT_HANDLER;
    };
    c.refer(c.a(1), &handler.name, &handler.values[..4]);
    0
}
