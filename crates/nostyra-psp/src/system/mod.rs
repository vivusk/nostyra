//! The system's functions, written anew from their documentation. Programs call them with an
//! instruction that has a number; which function that is, the program's own list says.

pub mod blocks;
pub mod dates;
pub mod dialog;
pub mod digests;
pub mod errors;
pub mod events;
pub mod files;
pub mod film;
pub mod fonts;
pub mod graphics;
pub mod heads;
pub mod keyboard;
pub mod locals;
pub mod locks;
pub mod mail;
pub mod mixer;
pub mod music;
pub mod pictures;
pub mod pipes;
pub mod pools;
pub mod report;
pub mod savedata;
pub mod settings;
pub mod sound;
pub mod sync;
pub mod table;
pub mod threads;
pub mod timers;
pub mod utility;

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use crate::clock::{NEVER, PICTURE};
use crate::cpu::Cpu;
use crate::ge::List;

/// Functions that a program may import.
pub const IMPORTS: usize = 4096;
/// Libraries that they come from.
pub const LIBRARIES: usize = 64;
pub const THREADS: usize = 128;
pub const OBJECTS: usize = 2048;
pub const HANDLES: usize = 64;
pub const LISTS: usize = 64;

/// 2026-01-01, 00:00: when the console is turned on if nobody says when that is.
const START: u64 = 1_767_225_600;

/// Where the system keeps its own code, in memory that programs do not use.
pub const RETURNS: u32 = 0x0800_0000;
/// The end of the stack for interrupts.
pub const INTERRUPT_STACK: u32 = 0x0802_0000;
/// Numbers of functions that only the system's own code calls.
pub mod own {
    pub const THREAD_ENDS: u32 = 0xF_FF00;
    pub const CALLBACK_ENDS: u32 = 0xF_FF01;
    pub const INTERRUPT_ENDS: u32 = 0xF_FF02;
}

/// What a thread does.
pub mod status {
    pub const FREE: u8 = 0;
    pub const READY: u8 = 1;
    pub const WAITING: u8 = 2;
    pub const DORMANT: u8 = 3;
}

/// What a thread waits for.
pub mod wait {
    pub const NOTHING: u8 = 0;
    /// For its deadline.
    pub const DELAY: u8 = 1;
    pub const SLEEP: u8 = 2;
    pub const THREAD_END: u8 = 3;
    pub const SEMAPHORE: u8 = 4;
    pub const EVENT_FLAG: u8 = 5;
    pub const FIXED_POOL: u8 = 6;
    pub const POOL: u8 = 7;
    pub const MAILBOX: u8 = 8;
    pub const PIPE_FULL: u8 = 9;
    pub const PIPE_EMPTY: u8 = 10;
    pub const MUTEX: u8 = 11;
    pub const GAP: u8 = 12;
    pub const LIST: u8 = 13;
    pub const DRAWING: u8 = 14;
    pub const FILE: u8 = 15;
    pub const PAD: u8 = 16;
    pub const LIGHT: u8 = 17;
    pub const LOCALS: u8 = 18;
    pub const VOLATILE: u8 = 19;
}

#[derive(Clone, Copy)]
pub struct Wait {
    pub kind: u8,
    /// It may run callbacks in the meantime.
    pub with_callbacks: bool,
    pub object: u32,
    /// What it asks for.
    pub wanted: [u32; 4],
    pub deadline: u64,
    /// What the function returns if the deadline comes first.
    pub late: u32,
    /// Where the program wants to know how much time was left.
    pub timeout: u32,
    pub order: u64,
}

impl Default for Wait {
    fn default() -> Self {
        Self {
            kind: wait::NOTHING,
            with_callbacks: false,
            object: 0,
            wanted: [0; 4],
            deadline: NEVER,
            late: 0,
            timeout: 0,
            order: 0,
        }
    }
}

state_fields!(Wait: kind, with_callbacks, object, wanted, deadline, late, timeout, order);

#[derive(Clone)]
pub struct Thread {
    pub uid: u32,
    pub name: [u8; 32],
    pub status: u8,
    pub entry: u32,
    pub first_priority: u32,
    pub priority: u32,
    pub attributes: u32,
    pub stack: u32,
    pub stack_size: u32,
    pub exit_status: u32,
    pub wakeups: u32,
    /// Among threads of the same priority, the lowest goes first.
    pub order: i64,
    pub wait: Wait,
    pub cpu: Cpu,
    /// The callback that it runs, and what it did before.
    pub callback: u32,
    pub cpu_before: Cpu,
    pub wait_before: Wait,
    /// It has turned interrupts off. They are on while others run.
    pub is_uninterrupted: bool,
    /// It does not run until another one lets it, whatever it waits for.
    pub is_suspended: bool,
}

state_fields!(Thread: uid, name, status, entry, first_priority, priority, attributes, stack,
    stack_size, exit_status, wakeups, order, wait, cpu, callback, cpu_before, wait_before,
    is_uninterrupted, is_suspended);

impl Thread {
    fn new() -> Self {
        Self {
            uid: 0,
            name: [0; 32],
            status: status::FREE,
            entry: 0,
            first_priority: 0,
            priority: 0,
            attributes: 0,
            stack: 0,
            stack_size: 0,
            exit_status: 0,
            wakeups: 0,
            order: 0,
            wait: Wait::default(),
            cpu: Cpu::new(),
            callback: 0,
            cpu_before: Cpu::new(),
            wait_before: Wait::default(),
            is_uninterrupted: false,
            is_suspended: false,
        }
    }
}

/// Kinds of [`Object`]s.
pub mod object {
    pub const FREE: u8 = 0;
    pub const SEMAPHORE: u8 = 1;
    pub const EVENT_FLAG: u8 = 2;
    pub const CALLBACK: u8 = 3;
    pub const FIXED_POOL: u8 = 4;
    pub const POOL: u8 = 5;
    pub const BLOCK: u8 = 6;
    pub const MODULE: u8 = 7;
    pub const ALARM: u8 = 8;
    pub const MUTEX: u8 = 9;
    pub const TIMER: u8 = 10;
    pub const MAILBOX: u8 = 11;
    pub const PIPE: u8 = 12;
    /// A mutex that is in the memory of the program.
    pub const LIGHT: u8 = 13;
    /// The library for fonts, and an open font.
    pub const LETTERS: u8 = 14;
    pub const FONT: u8 = 15;
    pub const EVENT_HANDLER: u8 = 16;
    /// Memory that each thread has a block of, and such a block.
    pub const LOCALS: u8 = 17;
    pub const LOCAL: u8 = 18;
}

/// Numbers of an object.
const VALUES: usize = 10;

/// Anything that a program makes and gets a number for. What the values mean, the functions
/// for its kind know.
#[derive(Clone, Copy)]
pub struct Object {
    pub uid: u32,
    pub kind: u8,
    pub name: [u8; 32],
    pub values: [u32; VALUES],
    pub time: u64,
}

impl Default for Object {
    fn default() -> Self {
        Self {
            uid: 0,
            kind: object::FREE,
            name: [0; 32],
            values: [0; VALUES],
            time: NEVER,
        }
    }
}

state_fields!(Object: uid, kind, name, values, time);

/// A list for the graphics engine in the queue.
#[derive(Clone, Copy, Default)]
pub struct Queued {
    /// 0 if there is none.
    pub uid: u32,
    pub list: List,
    pub callback: u32,
    /// Lower ones go first.
    pub order: i64,
    pub is_done: bool,
}

state_fields!(Queued: uid, list, callback, order, is_done);

impl StateItem for List {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.at);
        codec.item(&mut self.stall);
        codec.item(&mut self.offset);
        codec.item(&mut self.depth);
        for entry in &mut self.stack {
            codec.item(entry);
        }
    }
}

/// A path in a state, with zeros at its end.
pub type Text = [u8; 128];

/// `None` if it is too long.
pub fn text(from: &str) -> Option<Text> {
    let mut text = [0; 128];
    // There is always a zero.
    text.get_mut(..from.len())
        .filter(|_| from.len() < 128)?
        .copy_from_slice(from.as_bytes());
    Some(text)
}

pub fn text_of(text: &[u8]) -> String {
    let end = text.iter().position(|&byte| byte == 0);
    String::from_utf8_lossy(&text[..end.unwrap_or(text.len())]).into_owned()
}

/// A function of the program that is called in between.
#[derive(Clone, Copy, Default)]
pub struct Interrupt {
    pub entry: u32,
    pub arguments: [u32; 3],
    /// The alarm that calls it, if it is one.
    pub alarm: u32,
}

state_fields!(Interrupt: entry, arguments, alarm);

/// An open file or directory.
#[derive(Clone, Copy)]
pub struct Handle {
    pub is_used: bool,
    pub kind: u8,
    /// How the program has opened it.
    pub flags: u32,
    /// The first sector on the disc.
    pub place: u32,
    /// The path on the memory stick.
    pub name: Text,
    pub size: u32,
    pub at: u32,
    pub result: u64,
    /// When what it does in the background is finished.
    pub busy_until: u64,
    pub has_result: bool,
    pub closes: bool,
    /// The program has wanted to close it while it was busy, and may never come back.
    pub is_left: bool,
    /// What hears that something in the background is finished, with this argument, and when
    /// that is. 0 if there is nothing.
    pub callback: u32,
    pub argument: u32,
    pub tells_at: u64,
}

impl Default for Handle {
    fn default() -> Self {
        Self {
            is_used: false,
            kind: 0,
            flags: 0,
            place: 0,
            name: [0; 128],
            size: 0,
            at: 0,
            result: 0,
            busy_until: 0,
            has_result: false,
            closes: false,
            is_left: false,
            callback: 0,
            argument: 0,
            tells_at: 0,
        }
    }
}

state_fields!(Handle: is_used, kind, flags, place, name, size, at, result, busy_until, has_result, closes, is_left;
    since 2: callback, argument, tells_at);

/// One of the eight channels, or the ninth that takes everything at once.
#[derive(Clone, Copy, Default)]
pub struct Channel {
    pub is_reserved: bool,
    pub length: u32,
    pub format: u32,
    /// Samples per second.
    pub rate: u32,
    /// To the left and to the right.
    pub volume: [u32; 2],
    /// When it has played everything.
    pub free_at: u64,
}

state_fields!(Channel: is_reserved, length, format, rate, volume, free_at);

/// A dialog of the system.
#[derive(Clone, Copy, Default)]
pub struct Dialog {
    pub status: u32,
    pub parameters: u32,
    /// Pictures until it goes on.
    pub left: u32,
    /// What it shows, and what is chosen there: see `dialog.rs`.
    pub page: u32,
    pub chosen: u32,
    pub says_yes: bool,
    /// Buttons that were pressed before, so that one press is not two.
    pub pressed: u32,
    /// For later.
    pub values: [u32; 4],
}

state_fields!(Dialog: status, parameters, left, page, chosen, says_yes, pressed, values);

pub struct Kernel {
    pub threads: Vec<Thread>,
    pub objects: Vec<Object>,
    /// The function for each number, by its name's hash.
    pub imports: Vec<u32>,
    pub import_count: u32,
    /// The number of the library for each of them, and the libraries' names.
    pub import_libraries: Vec<u8>,
    pub libraries: Vec<[u8; 32]>,
    pub next_uid: u32,
    /// The thread that runs, or [`THREADS`].
    pub current: u32,
    pub first_order: i64,
    pub last_order: i64,
    pub wait_order: u64,
    pub interrupts: [Interrupt; 32],
    pub interrupt_count: u32,
    pub in_interrupt: bool,
    pub running: Interrupt,
    pub cpu_before: Cpu,
    pub may_switch: bool,
    /// Handlers for the gap between pictures: entry, argument, and whether they are on.
    pub gap_handlers: [[u32; 3]; 32],
    pub gp: u32,
    /// Where the program is, how large that is, and where it begins.
    pub program: [u32; 3],
    pub program_name: [u8; 32],
    /// The one that the system itself has made for the program.
    pub first_thread: u32,

    pub next_gap: u64,
    pub gaps: u32,
    pub frame: [u32; 3],
    pub next_frame: [u32; 3],
    pub lists: [Queued; LISTS],
    pub list_order: [i64; 2],
    pub list_uid: u32,
    /// When the graphics engine has come to where it stops, and why.
    pub drawn_at: u64,
    /// When it is done with what it has got so far.
    pub busy_until: u64,
    pub stop: [u32; 3],

    pub handles: [Handle; HANDLES],
    /// No callback hears of a file before this time.
    pub files_tell_at: u64,
    /// The folder for paths that do not say where they begin.
    pub folder: Text,
    /// When the console was turned on, in seconds since 1970 on the player's clock. States do
    /// not have it: they go on with the date of the day.
    pub start: u64,
    pub channels: [Channel; 9],
    pub pad: [u32; 2],
    pub pad_before: u32,
    pub has_new_pad: bool,
    pub savedata: Dialog,
    pub message: Dialog,
    pub keyboard: Dialog,
    /// For what is not there: see `keyboard.rs`.
    pub missing: Dialog,
    /// What the player has typed so far, with a zero behind it.
    pub typed: [u16; keyboard::MOST_LETTERS],
    pub megahertz: [u32; 2],
    pub has_volatile: bool,
    pub umd_callback: u32,
    /// What the program has set and may ask for: see `settings.rs`.
    pub settings: [u32; 8],
    pub film: film::Film,
    pub mixer: mixer::Mixer,
    pub music: music::Player,
    /// How many pieces there can be in ATRAC3+, and in ATRAC3.
    pub music_places: [u32; 2],

    /// How many threads and objects there are at most: behind them the tables are empty.
    /// These come from the tables and are not in a state.
    threads_end: usize,
    objects_end: usize,
}

impl StateItem for Kernel {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for thread in &mut self.threads {
            codec.item(thread);
        }
        for object in &mut self.objects {
            codec.item(object);
        }
        for import in &mut self.imports {
            codec.item(import);
        }
        for library in &mut self.import_libraries {
            codec.item(library);
        }
        for name in &mut self.libraries {
            codec.item(name);
        }
        macro_rules! fields {
            ($($field:ident),* $(,)?) => {
                $(codec.field(stringify!($field), &mut self.$field);)*
            };
        }
        fields!(
            import_count,
            next_uid,
            current,
            first_order,
            last_order,
            wait_order,
            interrupts,
            interrupt_count,
            in_interrupt,
            running,
            cpu_before,
            may_switch,
            gap_handlers,
            gp,
            program,
            program_name,
            first_thread,
            next_gap,
            gaps,
            frame,
            next_frame,
            lists,
            list_order,
            list_uid,
            drawn_at,
            busy_until,
            stop,
            handles,
            folder,
            channels,
            pad,
            pad_before,
            has_new_pad,
            savedata,
            message,
            keyboard,
            missing,
            typed,
            megahertz,
            has_volatile,
            umd_callback,
            settings,
            film,
            mixer,
            music,
            music_places,
        );
        codec.later_field(2, "files_tell_at", &mut self.files_tell_at);
    }
}

impl Kernel {
    pub fn new() -> Self {
        Self {
            threads: vec![Thread::new(); THREADS],
            objects: vec![Object::default(); OBJECTS],
            imports: vec![0; IMPORTS],
            import_count: 0,
            import_libraries: vec![0; IMPORTS],
            libraries: vec![[0; 32]; LIBRARIES],
            next_uid: 0x100,
            current: THREADS as u32,
            first_order: 0,
            last_order: 0,
            wait_order: 0,
            interrupts: [Interrupt::default(); 32],
            interrupt_count: 0,
            in_interrupt: false,
            running: Interrupt::default(),
            cpu_before: Cpu::new(),
            may_switch: true,
            gap_handlers: [[0; 3]; 32],
            gp: 0,
            program: [0; 3],
            program_name: [0; 32],
            first_thread: 0,
            next_gap: PICTURE,
            gaps: 0,
            frame: [0, 0, 3],
            next_frame: [0, 0, 3],
            lists: [Queued::default(); LISTS],
            list_order: [0; 2],
            list_uid: 0,
            drawn_at: NEVER,
            busy_until: 0,
            stop: [0; 3],
            handles: [Handle::default(); HANDLES],
            files_tell_at: NEVER,
            folder: [0; 128],
            start: START,
            channels: [Channel::default(); 9],
            pad: [0, 0x8080],
            pad_before: 0,
            has_new_pad: false,
            savedata: Dialog::default(),
            message: Dialog::default(),
            keyboard: Dialog::default(),
            missing: Dialog::default(),
            typed: [0; keyboard::MOST_LETTERS],
            megahertz: [222, 111],
            has_volatile: false,
            umd_callback: 0,
            settings: settings::FIRST,
            film: film::Film::default(),
            mixer: mixer::Mixer::default(),
            music: music::Player::default(),
            music_places: music::USUAL_PLACES,
            threads_end: 0,
            objects_end: 0,
        }
    }

    pub fn new_uid(&mut self) -> u32 {
        self.next_uid = self.next_uid.wrapping_add(1) & 0x7FFF_FFFF;
        self.next_uid
    }

    /// Makes an object. `None` if there are too many.
    pub fn add<const N: usize>(
        &mut self,
        kind: u8,
        name: [u8; 32],
        first: [u32; N],
    ) -> Option<u32> {
        let mut values = [0; VALUES];
        for (value, first) in values.iter_mut().zip(first) {
            *value = first;
        }
        let uid = self.new_uid();
        let mut objects = self.objects.iter();
        let place = objects.position(|object| object.kind == object::FREE)?;
        self.objects_end = self.objects_end.max(place + 1);
        self.objects[place] = Object {
            uid,
            kind,
            name,
            values,
            time: NEVER,
        };
        Some(uid)
    }

    /// The part of the table that is not empty. Threads and objects are looked through all the
    /// time.
    pub fn threads(&self) -> &[Thread] {
        &self.threads[..self.threads_end]
    }

    pub fn objects(&self) -> &[Object] {
        &self.objects[..self.objects_end]
    }

    /// A new thread has this number.
    pub fn has_thread(&mut self, number: usize) {
        self.threads_end = self.threads_end.max(number + 1);
    }

    pub fn after_loading(&mut self) {
        let mut threads = self.threads.iter();
        let last = threads.rposition(|thread| thread.uid != 0 || thread.status != status::FREE);
        self.threads_end = last.map_or(0, |last| last + 1);
        let mut objects = self.objects.iter();
        let last = objects.rposition(|object| object.kind != object::FREE);
        self.objects_end = last.map_or(0, |last| last + 1);
        for object in &mut self.objects[self.objects_end..] {
            *object = Object::default();
        }
    }

    pub fn object(&mut self, kind: u8, uid: u32) -> Option<&mut Object> {
        self.objects[..self.objects_end]
            .iter_mut()
            .find(|object| object.kind == kind && object.uid == uid)
    }

    /// A list for the graphics engine. No list has the number 0.
    pub fn list(&mut self, uid: u32) -> Option<&mut Queued> {
        let mut lists = self.lists.iter_mut();
        lists.find(|list| uid != 0 && list.uid == uid)
    }

    pub fn remove(&mut self, kind: u8, uid: u32) -> Option<Object> {
        self.object(kind, uid).map(std::mem::take)
    }
}

impl Default for Kernel {
    fn default() -> Self {
        Self::new()
    }
}

/// A console with a program that does nothing.
#[cfg(test)]
#[allow(clippy::expect_used)]
pub fn idle_console() -> crate::console::Console {
    use crate::console::Console;
    // An ELF file with an empty description of the module, and one instruction.
    let mut file = b"\x7FELF\x01\x01\x01".to_vec();
    file.resize(16, 0);
    let place = 0x0880_4000;
    for word in [2 | 8 << 16, 1, place, 52, 0, 0, 52 | 32 << 16, 1, 0] {
        file.extend(u32::to_le_bytes(word));
    }
    for word in [1, 84, place, 84, 64, 64, 7, 4] {
        file.extend(u32::to_le_bytes(word));
    }
    file.resize(84 + 64, 0);
    Console::with_program(file).expect("the program starts")
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod dialog_tests;

#[cfg(test)]
#[allow(clippy::expect_used)]
pub mod desk;

#[cfg(test)]
#[allow(clippy::expect_used)]
mod objects_tests;

#[cfg(test)]
#[allow(clippy::expect_used)]
mod dates_tests;
#[cfg(test)]
mod noise_tests;
#[cfg(test)]
mod settings_tests;
