//! What the system tells a program about its threads and about what it has made.

use super::{errors, object, status, wait, Thread};
use crate::console::Console;

impl Console {
    /// Describes something. The program has written how large the description may be: 0 if it
    /// wants none.
    pub fn refer(&mut self, to: u32, name: &[u8; 32], values: &[u32]) {
        if self.read_word(to) == 0 {
            return;
        }
        self.write_word(to, 36 + 4 * values.len() as u32);
        self.write_bytes(to.wrapping_add(4), name);
        self.write_words(to.wrapping_add(36), values);
    }

    /// The same for what has no name.
    fn refer_nameless(&mut self, to: u32, values: &[u32]) {
        if self.read_word(to) != 0 {
            self.write_word(to, 4 + 4 * values.len() as u32);
            self.write_words(to.wrapping_add(4), values);
        }
    }

    pub fn write_words(&mut self, to: u32, values: &[u32]) {
        for (i, &value) in values.iter().enumerate() {
            self.write_word(to.wrapping_add(4 * i as u32), value);
        }
    }
}

/// Attributes that each thread of a program has, whatever it asks for.
const ALWAYS: u32 = 0x8000_00FF;

/// What a thread does, as bits.
fn state_of(thread: &Thread, is_running: bool) -> u32 {
    let suspended = if thread.is_suspended { 8 } else { 0 };
    match thread.status {
        status::READY if is_running => 1,
        status::READY if thread.is_suspended => 8,
        status::READY => 2,
        status::WAITING => 4 | suspended,
        _ => 16,
    }
}

/// What a thread waits for: the number of the kind, and of the object.
fn wait_of(thread: &Thread) -> [u32; 2] {
    let object = thread.wait.object;
    if thread.status != status::WAITING {
        return [0; 2];
    }
    match thread.wait.kind {
        wait::SLEEP => [1, 0],
        wait::DELAY => [2, thread.uid],
        wait::SEMAPHORE => [3, object],
        wait::EVENT_FLAG => [4, object],
        wait::MAILBOX => [5, object],
        wait::POOL => [6, object],
        wait::FIXED_POOL => [7, object],
        wait::PIPE_FULL | wait::PIPE_EMPTY => [8, object],
        wait::THREAD_END => [9, object],
        wait::MUTEX => [13, object],
        wait::LIGHT => [14, object],
        // No document gives numbers for the rest.
        _ => [0; 2],
    }
}

pub fn refer_thread(c: &mut Console) -> u32 {
    let to = c.a(1);
    let Some(number) = c.thread(c.a(0)) else {
        return errors::UNKNOWN_THREAD;
    };
    let is_running = number == c.kernel.current as usize;
    let thread = &c.kernel.threads[number];
    let [kind, object] = wait_of(thread);
    let exit_status = match thread.status {
        status::DORMANT => thread.exit_status,
        _ => errors::NOT_DORMANT,
    };
    let name = thread.name;
    let values = [
        thread.attributes | ALWAYS,
        state_of(thread, is_running),
        thread.entry,
        thread.stack,
        thread.stack_size,
        c.kernel.gp,
        thread.first_priority,
        thread.priority,
        kind,
        object,
        thread.wakeups,
        exit_status,
        // How long it has run, and how often others came in between: nobody counts that.
        0,
        0,
        0,
        0,
        0,
    ];
    c.refer(to, &name, &values);
    0
}

pub fn refer_run(c: &mut Console) -> u32 {
    let to = c.a(1);
    let Some(number) = c.thread(c.a(0)) else {
        return errors::UNKNOWN_THREAD;
    };
    let is_running = number == c.kernel.current as usize;
    let thread = &c.kernel.threads[number];
    let [kind, object] = wait_of(thread);
    let state = state_of(thread, is_running);
    let (priority, wakeups) = (thread.priority, thread.wakeups);
    let values = [state, priority, kind, object, wakeups, 0, 0, 0, 0, 0];
    c.refer_nameless(to, &values);
    0
}

pub fn refer_callback(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    let Some(callback) = c.kernel.object(object::CALLBACK, uid).copied() else {
        return errors::UNKNOWN_CALLBACK;
    };
    let [entry, common, thread, count, argument, ..] = callback.values;
    let values = [thread, entry, common, count, argument];
    c.refer(to, &callback.name, &values);
    0
}

pub fn refer_alarm(c: &mut Console) -> u32 {
    let (uid, to) = (c.a(0), c.a(1));
    let Some(alarm) = c.kernel.object(object::ALARM, uid).copied() else {
        return errors::UNKNOWN_ALARM;
    };
    let time = alarm.time / crate::clock::MICROSECOND;
    let [entry, common, ..] = alarm.values;
    c.refer_nameless(to, &[time as u32, (time >> 32) as u32, entry, common]);
    0
}

/// How long nothing ran, and how often that changed: nobody counts that.
pub fn refer_system(c: &mut Console) -> u32 {
    c.refer_nameless(c.a(0), &[0; 6]);
    0
}

/// The numbers of the kinds of objects, from `pspthreadman.h`. Threads are 1.
const KINDS: [(u32, u8); 10] = [
    (2, object::SEMAPHORE),
    (3, object::EVENT_FLAG),
    (4, object::MAILBOX),
    (5, object::POOL),
    (6, object::FIXED_POOL),
    (7, object::PIPE),
    (8, object::CALLBACK),
    (9, object::EVENT_HANDLER),
    (10, object::ALARM),
    (11, object::TIMER),
];

pub fn list_uids(c: &mut Console) -> u32 {
    let [which, to, most, count_to] = [0, 1, 2, 3].map(|i| c.a(i));
    let is_meant: fn(&Thread) -> bool = match which {
        1 => |_| true,
        64 => |thread| thread.status == status::WAITING && thread.wait.kind == wait::SLEEP,
        65 => |thread| thread.status == status::WAITING && thread.wait.kind == wait::DELAY,
        66 => |thread| thread.is_suspended,
        67 => |thread| thread.status == status::DORMANT,
        _ => |_| false,
    };
    let threads = c.kernel.threads().iter();
    let threads = threads.filter(|thread| thread.status != status::FREE && is_meant(thread));
    let mut uids: Vec<u32> = threads.map(|thread| thread.uid).collect();
    if let Some((_, kind)) = KINDS.iter().find(|(number, _)| *number == which) {
        let objects = c.kernel.objects().iter();
        let objects = objects.filter(|object| object.kind == *kind);
        uids.extend(objects.map(|object| object.uid));
    } else if !matches!(which, 1 | 64..=67) {
        return errors::ILLEGAL_KIND;
    }
    uids.sort_unstable();
    if count_to != 0 {
        c.write_word(count_to, uids.len() as u32);
    }
    uids.truncate(most as usize);
    c.write_words(to, &uids);
    uids.len() as u32
}

pub fn kind_of(c: &mut Console) -> u32 {
    let uid = c.a(0);
    if uid != 0 && c.thread(uid).is_some() {
        return 1;
    }
    let object = c.kernel.objects().iter().find(|object| object.uid == uid);
    let kind = object.and_then(|object| KINDS.iter().find(|(_, kind)| *kind == object.kind));
    kind.map_or(errors::ILLEGAL_ARGUMENT, |(number, _)| *number)
}
