//! Real states, one written by each version with every part of the console at work: later
//! versions have to read them and go on.

#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use nostyra_core_kit::{SavedState, StateCodec, StateItem};

use crate::atrac3plus::pieces::{Piece, PIECES};
use crate::clock::{MICROSECOND, NEVER};
use crate::console::Console;
use crate::disc::Disc;
use crate::h264::streams::STREAMS;
use crate::save_state::VERSION;
use crate::system::desk::Desk;
use crate::system::film::tests as films;
use crate::system::table::hash_of;
use crate::system::{Dialog, Interrupt, Kernel};

/// What each version saves. Once a version is released its row stays: a changed one means that
/// states of players can no longer be read.
const LAYOUTS: [u64; VERSION as usize] = [0x178D_D656_0755_BF54, 0x8ADF_0CE5_CF5A_40BA];

/// What a state, the picture and the sound come to, after the file of each version was loaded
/// and everything in it has gone on for a while. Another number means that the emulation does
/// something else than before: change it only if that was the aim. The files themselves never
/// change.
const AFTERWARDS: [u64; VERSION as usize] = [0x799B_939F_9541_0BFE, 0xBFD0_3CEE_A562_5082];

const SONG: &[u8] = include_bytes!("../tests/atrac3/shared.at3");
/// One in ATRAC3+, which states have since version 2.
const PLUS_SONG: Piece = PIECES[0];

/// All that the sample needs of the main memory, with the film at its start.
const RESERVED: [u32; 2] = [0x0894_0000, 0x0016_0000];
// Where the sample's own things are.
const DATA: u32 = 0x0896_0000;
const CODE: u32 = DATA;
const NAME: u32 = DATA + 0x1000;
const WORDS: u32 = DATA + 0x2000;
const LIST: u32 = DATA + 0x3000;
const MUSIC: u32 = DATA + 0x4000;
const HEARD: u32 = DATA + 0x6000;
const MIXER: u32 = DATA + 0x8000;
const SAMPLES: u32 = DATA + 0x9000;
const MIXED: u32 = DATA + 0xA000;
const ASK: u32 = DATA + 0xC000;
const TYPED: u32 = DATA + 0xD000;
const PLUS_MUSIC: u32 = DATA + 0x1_0000;
const SOUND: u32 = DATA + 0x1_8000;

/// Functions of the program: one that only goes back, and one that plays sound for ever.
const GOES_BACK: u32 = CODE;
const PLAYS: u32 = CODE + 0x40;
const GRAIN: u32 = 256;
/// The numbers of the songs.
const PLUS_PIECE: u32 = 0;
const PIECE: u32 = 1;

const CROSS: u32 = 0x4000;
const RIGHT: u32 = 0x20;
const START: u32 = 8;

fn asset(name: &str) -> PathBuf {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-assets");
    Path::new(folder).join(name)
}

/// The program that draws as much as games do, with a disc in the drive.
fn console() -> Console {
    let mut console = Console::open(&asset("roms/nostyra-test-psp-load.elf")).unwrap();
    console.disc = Some(Disc::open(&asset("roms/nostyra-test-psp.iso")).unwrap());
    console
}

fn fixture(version: u32) -> PathBuf {
    asset(&format!("states/nostyra_psp/v{version}.state.gz"))
}

fn state(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

/// Only what this version saves, so that it stays the same with later ones.
fn fields(console: &mut Console, version: u32) -> Vec<u8> {
    let mut size = StateCodec::measure(0, version);
    console.sync_state(&mut size, 0);
    let mut fields = vec![0; size.position()];
    console.sync_state(&mut StateCodec::save(&mut fields, 0, version), 0);
    fields
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

fn bytes(save: impl Fn(&mut StateCodec<'_>)) -> Vec<u8> {
    let mut size = StateCodec::measure(0, VERSION);
    save(&mut size);
    let mut bytes = vec![0; size.position()];
    save(&mut StateCodec::save(&mut bytes, 0, VERSION));
    bytes
}

fn item(item: &mut impl StateItem) -> Vec<u8> {
    let item = RefCell::new(item);
    bytes(|codec| codec.item(&mut **item.borrow_mut()))
}

/// Everything but the main memory that this version saves, by its name.
fn parts(console: &mut Console, version: u32) -> Vec<(&'static str, Vec<u8>)> {
    let scratch = console.bus.scratch.to_vec();
    let video = {
        let ge = RefCell::new(&mut console.bus.ge);
        bytes(|codec| ge.borrow_mut().sync(codec))
    };
    // Video memory comes first there.
    let (vram, engine) = video.split_at(crate::vram::VRAM);
    let (palette, rest) = engine.split_at(crate::texture::PALETTE);
    // Hidden or not, two addresses, the registers, and the matrices with those of the bones.
    let bones = rest.len() - 8 * 12 * 4;
    let mut parts = vec![
        ("scratch pad", scratch),
        ("video memory", vram.to_vec()),
        ("palette", palette.to_vec()),
        ("hidden box", rest[..1].to_vec()),
        ("vertices", rest[1..5].to_vec()),
        ("indices", rest[5..9].to_vec()),
        ("registers", rest[9..bones].to_vec()),
        ("bones", rest[bones..].to_vec()),
        ("speaker", item(&mut console.speaker)),
        ("processor", item(&mut console.cpu)),
        ("clock", item(&mut console.clock)),
    ];
    let kernel = &mut console.kernel;
    macro_rules! fields {
        ($($field:ident),* $(,)?) => {
            $(parts.push((stringify!($field), item(&mut kernel.$field)));)*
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
    if version >= 2 {
        parts.push(("ATRAC3+", item(&mut kernel.music[0])));
        parts.push(("callbacks of files", item(&mut kernel.files_tell_at)));
        parts.push(("sound of films", item(&mut *kernel.film.sound)));
    }
    parts
}

/// The kinds of everything that programs make and wait for.
fn kinds(kernel: &Kernel) -> [Vec<u8>; 3] {
    let objects: BTreeSet<u8> = kernel.objects().iter().map(|object| object.kind).collect();
    let waits: BTreeSet<u8> = kernel.threads().iter().map(|it| it.wait.kind).collect();
    let states: BTreeSet<u8> = kernel.threads().iter().map(|it| it.status).collect();
    [objects, waits, states].map(|kinds| kinds.into_iter().collect())
}

#[test]
fn released_state_layouts_never_change() {
    let layouts: Vec<u64> = (1..=VERSION)
        .map(|version| {
            let mut codec = StateCodec::describe(version);
            console().sync_state(&mut codec, 0);
            codec.fingerprint()
        })
        .collect();
    assert!(layouts == LAYOUTS, "now {layouts:#X?}");
}

#[test]
fn states_written_by_every_version_go_on() {
    for version in 1..=VERSION {
        let file = std::fs::File::open(fixture(version)).unwrap();
        let mut saved = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut saved).unwrap();
        assert_eq!(saved[8..12], version.to_le_bytes());
        let mut console = console();
        // Before there is a program.
        let program = std::mem::take(&mut console.kernel);
        let fresh = parts(&mut console, version);
        console.kernel = program;
        assert!(console.load_state(&saved), "version {version}");
        if version == VERSION {
            let again = state(&mut console);
            let changed: Vec<usize> = (0..saved.len()).filter(|&i| again[i] != saved[i]).collect();
            assert!(
                changed.is_empty(),
                "{} bytes from {}",
                changed.len(),
                changed[0]
            );
        }
        let now = parts(&mut console, version).into_iter().zip(fresh);
        let untouched = now.filter(|((_, now), (_, fresh))| now == fresh);
        let untouched: Vec<_> = untouched.map(|((name, _), _)| name).collect();
        assert!(untouched.is_empty(), "{untouched:?} as at power-on");
        // Semaphores to local blocks, delays to the memory of the system.
        let [objects, waits, states] = kinds(&console.kernel);
        assert!(objects
            .iter()
            .filter(|&&kind| kind != 0)
            .copied()
            .eq(1..=18));
        assert!(waits.iter().copied().eq(0..=19), "{waits:?}");
        assert!([1, 2, 3].iter().all(|state| states.contains(state)));
        assert!(console.is_stalled() && console.kernel.busy_until > console.clock);
        assert_eq!(console.kernel.drawn_at, NEVER);

        let after = go_on(console, version);
        let wanted = AFTERWARDS[version as usize - 1];
        assert!(after == wanted, "version {version}: now {after:#X}");
    }
}

/// Lets everything of a loaded state go on. What comes out of that.
fn go_on(mut console: Console, version: u32) -> u64 {
    let (mut pictures, mut heard) = (BTreeSet::new(), Vec::new());
    for _ in 0..12 {
        console.run_picture(true);
        let dots = console.picture.iter().flat_map(|dot| dot.to_le_bytes());
        pictures.insert(hash(&dots.collect::<Vec<u8>>()));
        heard.append(&mut console.audio);
    }
    assert!(pictures.len() >= 4, "version {version} draws nothing");
    let loudest = heard.iter().map(|sample| sample.unsigned_abs()).max();
    assert!(loudest > Some(1000), "version {version} is silent");

    let mut desk = Sample::with(console);
    // The song and the film go on.
    assert_eq!(desk.music(PIECE), (0, 1024));
    if version >= 2 {
        assert_eq!(desk.music(PLUS_PIECE), (0, 2048));
        desk.film_sound(3);
    }
    assert!(desk.film(3) > 0, "version {version}: no film");
    // The keyboard has what was typed, and takes more.
    for pad in [0, RIGHT, 0, CROSS, 0, START].into_iter().chain([0; 13]) {
        desk.press(pad);
    }
    let console = &mut desk.desk.console;
    assert_eq!(console.read_bytes(TYPED, 10), *b"q\0q\0w\0e\0\0\0");

    let mut after = fields(console, version);
    after.extend(pictures.into_iter().flat_map(u64::to_le_bytes));
    after.extend(heard.into_iter().flat_map(i16::to_le_bytes));
    hash(&after)
}

/// A console, and calls of threads that are not the program's own.
struct Sample {
    desk: Desk,
    /// The thread that makes everything.
    maker: u32,
    film: Vec<Vec<u8>>,
    import: u32,
}

impl Sample {
    fn with(console: Console) -> Self {
        let import = console.kernel.imports[0];
        let mut sample = Self {
            desk: Desk { console },
            maker: 0,
            film: films::film(STREAMS[1].0),
            import,
        };
        sample.maker = sample.thread(GOES_BACK, 0x70);
        sample.desk.become_thread(sample.maker);
        sample
    }

    fn thread(&mut self, entry: u32, priority: u32) -> u32 {
        let c = &mut self.desk.console;
        let mut name = [0; 32];
        name[..6].copy_from_slice(b"sample");
        let uid = c.create_thread(name, entry, priority, 0x1000, 0x8000_0000);
        assert_eq!(c.start_thread(uid, 4, NAME), 0);
        uid
    }

    /// A call of the maker. An error is not what the sample is for.
    fn make(&mut self, name: &str, arguments: &[u32]) -> u32 {
        let mut result = self.desk.call_as(self.maker, name, arguments);
        // Files take their time.
        if self.desk.waits(self.maker) {
            let c = &mut self.desk.console;
            c.clock = c.kernel.threads[c.thread(self.maker).unwrap()]
                .wait
                .deadline;
            c.check_events();
            result = self.desk.returned(self.maker);
        }
        assert!((result as i32) >= 0, "{name} {result:#x}");
        result
    }

    /// Another thread that waits in this function.
    fn wait(&mut self, name: &str, arguments: &[u32]) -> u32 {
        let uid = self.thread(GOES_BACK, 0x60);
        self.desk.call_as(uid, name, arguments);
        assert!(
            self.desk.waits(uid),
            "{name}: {:#x}",
            self.desk.returned(uid)
        );
        self.desk.become_thread(self.maker);
        uid
    }

    fn text(&mut self, at: u32, text: &str) -> u32 {
        self.desk.console.write_bytes(at, text.as_bytes());
        self.desk.console.write_bytes(at + text.len() as u32, &[0]);
        at
    }

    /// Decodes a block of the song: the result, and how many samples there are.
    fn music(&mut self, piece: u32) -> (u32, u32) {
        let arguments = [piece, HEARD, WORDS, WORDS + 4, WORDS + 8];
        let result = self.make("sceAtracDecodeData", &arguments);
        (result, self.desk.console.read_word(WORDS))
    }

    /// Gives a film some packets and decodes so many pictures. How many it has shown.
    fn film(&mut self, count: usize) -> usize {
        use films::{HANDLE, PICTURE_UNIT, POINTER};
        self.desk.become_thread(self.maker);
        let mut shown = 0;
        for _ in 0..count {
            films::feed(&mut self.desk.console, &self.film, 4);
            self.make("sceMpegGetAvcAu", &[HANDLE, 1, PICTURE_UNIT, 0]);
            let arguments = [HANDLE, PICTURE_UNIT, 512, POINTER, POINTER + 4];
            self.make("sceMpegAvcDecode", &arguments);
            shown += self.desk.console.read_word(POINTER + 4) as usize;
        }
        shown
    }

    /// Decodes a block of the other song as sound of the film.
    fn film_sound(&mut self, number: usize) {
        let mut sound = vec![0x0F, 0xD0, 0x28, (PLUS_SONG.size / 8 - 1) as u8, 0, 0, 0, 0];
        sound.extend(PLUS_SONG.blocks().nth(number).unwrap());
        self.desk.console.write_bytes(SOUND, &sound);
        self.desk.console.write_word(WORDS + 16, SOUND);
        self.desk.console.write_word(WORDS + 20, sound.len() as u32);
        self.make("sceMpegAtracDecode", &[films::HANDLE, WORDS, HEARD, 1]);
        assert!(self
            .desk
            .console
            .read_bytes(HEARD, 8192)
            .iter()
            .any(|&byte| byte != 0));
    }

    /// One picture of the keyboard.
    fn press(&mut self, pad: u32) {
        self.desk.console.kernel.pad[0] = pad;
        self.make("sceUtilityOskGetStatus", &[]);
        self.make("sceUtilityOskUpdate", &[1]);
    }

    /// Writes the functions that threads and the system call.
    fn write_code(&mut self, list: u32) {
        let c = &mut self.desk.console;
        // Back, with a number that lets timers go on.
        let mut code = vec![0x03E0_0008, 0x2402_1388];
        code.resize(((PLAYS - CODE) / 4) as usize, 0);
        let mut call = |name: &str, arguments: &[u32]| {
            for (register, &value) in (4..).zip(arguments) {
                code.push(0x3C00_0000 | register << 16 | value >> 16);
                code.push(0x3400_0000 | register << 21 | register << 16 | value & 0xFFFF);
            }
            let number = c.kernel.import_count;
            c.kernel.imports[number as usize] = hash_of(name).unwrap();
            c.kernel.import_count += 1;
            code.push(number << 6 | 12);
        };
        call("sceKernelResumeDispatchThread", &[1]);
        call("__sceSasCore", &[MIXER, MIXED]);
        call("sceAudioOutputBlocking", &[5, 0x7000, MIXED]);
        // The list may be read to its end now.
        call("sceGeListUpdateStallAddr", &[list, 0]);
        code.extend([0x0800_0000 | PLAYS >> 2 & 0x03FF_FFFF, 0]);
        let code: Vec<u8> = code.into_iter().flat_map(u32::to_le_bytes).collect();
        c.write_bytes(CODE, &code);
        c.find_functions();
    }

    /// Something of each kind, and who waits for it.
    fn make_objects(&mut self) {
        let out = |i: u32| WORDS + 0x100 + 16 * i;
        self.desk.console.write_word(out(0), 9_000_000);
        let semaphore = self.make("sceKernelCreateSema", &[NAME, 0x100, 1, 5, 0]);
        self.wait("sceKernelWaitSemaCB", &[semaphore, 2, out(0)]);
        let flag = self.make("sceKernelCreateEventFlag", &[NAME, 0x200, 1, 0]);
        self.wait("sceKernelWaitEventFlag", &[flag, 6, 0x21, out(1), 0]);
        let blocks = self.make("sceKernelCreateFpl", &[NAME, 2, 0, 60, 1, 0]);
        self.make("sceKernelTryAllocateFpl", &[blocks, out(2)]);
        self.wait("sceKernelAllocateFpl", &[blocks, out(3), 0]);
        let pool = self.make("sceKernelCreateVpl", &[NAME, 2, 0, 0x400, 0]);
        self.make("sceKernelTryAllocateVpl", &[pool, 0x300, out(4)]);
        self.wait("sceKernelAllocateVpl", &[pool, 0x200, out(5), 0]);
        let full = self.make("sceKernelCreateMbx", &[NAME, 0, 0]);
        self.make("sceKernelSendMbx", &[full, out(6)]);
        let empty = self.make("sceKernelCreateMbx", &[NAME, 0, 0]);
        self.wait("sceKernelReceiveMbx", &[empty, out(7), 0]);
        let full = self.make("sceKernelCreateMsgPipe", &[NAME, 2, 0, 16, 0]);
        self.make("sceKernelTrySendMsgPipe", &[full, NAME, 12, 0, 0]);
        self.wait("sceKernelSendMsgPipe", &[full, NAME, 8, 0, out(8), 0]);
        let empty = self.make("sceKernelCreateMsgPipe", &[NAME, 2, 0, 0, 0]);
        self.wait(
            "sceKernelReceiveMsgPipe",
            &[empty, out(9), 8, 0, out(10), 0],
        );
        let mutex = self.make("sceKernelCreateMutex", &[NAME, 0x200, 2, 0]);
        self.wait("sceKernelLockMutex", &[mutex, 1, 0]);
        let light = WORDS + 0x80;
        self.make("sceKernelCreateLwMutex", &[light, NAME, 0x200, 1, 0]);
        self.wait("sceKernelLockLwMutex", &[light, 1, 0]);
        let locals = self.make("sceKernelCreateTlspl", &[NAME, 2, 0, 32, 1, 0]);
        self.make("sceKernelGetTlsAddr", &[locals]);
        self.wait("sceKernelGetTlsAddr", &[locals]);
        self.make("scePowerVolatileMemLock", &[0, out(11), out(12)]);
        self.wait("scePowerVolatileMemLock", &[0, out(13), out(14)]);
        let block = [2, NAME, 1, 0x1234, 0];
        self.make("sceKernelAllocPartitionMemory", &block);
        self.wait("sceKernelDelayThread", &[400_000]);
        self.wait("sceDisplayWaitVblankStart", &[]);
        self.desk.console.kernel.has_new_pad = false;
        self.wait("sceCtrlReadBufferPositive", &[out(15), 1]);
        self.wait("sceKernelWaitThreadEnd", &[self.maker, 0]);
    }

    /// Functions of the program that something calls.
    fn make_calls(&mut self) {
        let handler = [NAME, 0xFFFF_FFF0, 12, GOES_BACK, 7];
        self.make("sceKernelRegisterThreadEventHandler", &handler);
        self.make("sceKernelSetAlarm", &[50_000, GOES_BACK, 1]);
        let timer = self.make("sceKernelCreateVTimer", &[NAME, 0]);
        self.make(
            "sceKernelSetVTimerHandlerWide",
            &[timer, 0, 30_000, 0, GOES_BACK, 2],
        );
        self.make("sceKernelStartVTimer", &[timer]);
        self.make("sceKernelRegisterSubIntrHandler", &[30, 4, GOES_BACK, 3]);
        self.make("sceKernelEnableSubIntr", &[30, 4]);
        for (i, word) in [GOES_BACK, 4, GOES_BACK, 5].into_iter().enumerate() {
            self.desk.console.write_word(WORDS + 4 * i as u32, word);
        }
        self.make("sceGeSetCallback", &[WORDS]);
        let callback = self.make("sceKernelCreateCallback", &[NAME, GOES_BACK, 6]);
        self.make("sceUmdRegisterUMDCallBack", &[callback]);
        // One waits, another one runs its callback, one is held, and one has ended.
        self.wait("sceKernelSleepThreadCB", &[]);
        let runs = self.thread(GOES_BACK, 0x50);
        let own = self
            .desk
            .call_as(runs, "sceKernelCreateCallback", &[NAME, GOES_BACK, 7]);
        self.desk.call("sceKernelSleepThreadCB", &[]);
        self.desk.begin_callback(runs, own);
        let held = self.wait("sceKernelSleepThread", &[]);
        self.make("sceKernelSuspendThread", &[held]);
        let alone = self.thread(GOES_BACK, 0x60);
        self.desk.call_as(alone, "sceKernelCpuSuspendIntr", &[]);
        self.desk.call("sceKernelDelayThread", &[300_000]);
        let ended = self.thread(GOES_BACK, 0x60);
        self.make("sceKernelWakeupThread", &[ended]);
        self.make("sceKernelTerminateThread", &[ended]);
    }

    /// A file and a folder that are open, and another file that nobody reads yet.
    fn open_files(&mut self) -> u32 {
        let folder = self.text(ASK, "ms0:/DATA");
        self.make("sceIoMkdir", &[folder, 0o777]);
        self.make("sceIoChdir", &[folder]);
        let path = self.text(ASK, "ONE.BIN");
        let file = self.make("sceIoOpen", &[path, 0x602, 0o777]);
        self.make("sceIoWrite", &[file, SAMPLES, 3000]);
        self.make("sceIoClose", &[file]);
        let file = self.make("sceIoOpen", &[path, 1, 0]);
        self.make("sceIoRead", &[file, WORDS + 0x800, 100]);
        let path = self.text(ASK, "disc0:/PSP_GAME/SYSDIR");
        let folder = self.make("sceIoDopen", &[path]);
        self.make("sceIoDread", &[folder, WORDS + 0x800]);
        let path = self.text(ASK, "disc0:/PSP_GAME/SYSDIR/EBOOT.BIN");
        let file = self.make("sceIoOpen", &[path, 1, 0]);
        self.make("sceIoLseek32", &[file, 1000, 0]);
        file
    }

    fn make_sound(&mut self) {
        let wave = |i: i32| (i * 2003 % 24_000 - 12_000) as i16;
        let samples: Vec<u8> = (0..2000).flat_map(|i| wave(i).to_le_bytes()).collect();
        self.desk.console.write_bytes(SAMPLES, &samples);
        self.make("__sceSasInit", &[MIXER, GRAIN, 32, 0, 44_100]);
        // Samples, compressed blocks (whatever they say), and noise.
        self.make("__sceSasSetVoicePCM", &[MIXER, 0, SAMPLES, 1900, 100]);
        self.make("__sceSasSetVoice", &[MIXER, 1, SAMPLES, 0x800, 1]);
        self.make("__sceSasSetNoise", &[MIXER, 2, 40]);
        for voice in 0..3 {
            let volume = [MIXER, voice, 0x800, 0x700, 0xA00, 0x900];
            self.make("__sceSasSetVolume", &volume);
            self.make("__sceSasSetPitch", &[MIXER, voice, 0xB37]);
            self.make("__sceSasSetADSRmode", &[MIXER, voice, 15, 0, 1, 0, 1]);
            let rates = [MIXER, voice, 15, 0x10_0000, 0x4000, 0x100, 0x2000];
            self.make("__sceSasSetADSR", &rates);
            self.make("__sceSasSetSL", &[MIXER, voice, 0x3000_0000]);
            self.make("__sceSasSetKeyOn", &[MIXER, voice]);
        }
        self.make("__sceSasRevType", &[MIXER, 4]);
        self.make("__sceSasRevParam", &[MIXER, 40, 60]);
        self.make("__sceSasRevVON", &[MIXER, 1, 1]);
        self.make("__sceSasRevEVOL", &[MIXER, 0x900, 0x800]);
        self.make("sceAudioChReserve", &[5, GRAIN, 0]);
        for _ in 0..9 {
            self.make("__sceSasCore", &[MIXER, MIXED]);
        }
        // Longer than a picture, so that some of it is still to be heard.
        self.make("sceAudioChReserve", &[1, 0x800, 0x10]);
        self.make("sceAudioOutputPanned", &[1, 0x3000, 0x4000, SAMPLES]);

        self.desk.console.write_bytes(MUSIC, &SONG[..1000]);
        let piece = self.make("sceAtracSetHalfwayBufferAndGetID", &[MUSIC, 1000, 0x1000]);
        assert_eq!(piece, PIECE);
        self.make("sceAtracSetLoopNum", &[PIECE, 2]);
        assert_eq!(self.music(PIECE), (0, 955));
        assert_eq!(self.music(PIECE), (0, 1024));
        // Some more of it, for whoever loads this.
        let words = [WORDS, WORDS + 4, WORDS + 8];
        self.make(
            "sceAtracGetStreamDataInfo",
            &[&[PIECE][..], &words].concat(),
        );
        let [to, room, from] = words.map(|at| self.desk.console.read_word(at));
        let more = &SONG[from as usize..][..room as usize];
        assert!(room >= 1000, "{room}");
        self.desk.console.write_bytes(to, more);
        self.make("sceAtracAddStreamData", &[PIECE, room]);

        let file = PLUS_SONG.file;
        self.desk.console.write_bytes(PLUS_MUSIC, file);
        let piece = self.make("sceAtracSetDataAndGetID", &[PLUS_MUSIC, file.len() as u32]);
        assert_eq!(piece, PLUS_PIECE);
        for length in [2048 - 368, 2048] {
            assert_eq!(self.music(PLUS_PIECE), (0, length));
        }
    }

    fn open_keyboard(&mut self) {
        let field = ASK + 0x100;
        for (i, word) in [64, 1, 1].into_iter().enumerate() {
            self.desk.console.write_word(ASK + 4 * i as u32, word);
        }
        for (i, word) in (4..).zip([17, 19, 18, 16]) {
            self.desk.console.write_word(ASK + 4 * (i - 1), word);
        }
        self.desk.console.write_word(ASK + 48, 1);
        self.desk.console.write_word(ASK + 52, field);
        let words = [0, 0, 2, 0, 0, 1, 0, NAME, 0, 20, TYPED, 0, 12];
        for (i, word) in words.into_iter().enumerate() {
            self.desk.console.write_word(field + 4 * i as u32, word);
        }
        self.make("sceUtilityOskInitStart", &[ASK]);
        self.make("sceUtilityOskGetStatus", &[]);
        for pad in [0, CROSS, 0, CROSS, 0, RIGHT, 0, CROSS] {
            self.press(pad);
        }
        // There is one dialog at a time. These were shut down.
        let kernel = &mut self.desk.console.kernel;
        for dialog in [
            &mut kernel.savedata,
            &mut kernel.message,
            &mut kernel.missing,
        ] {
            *dialog = Dialog {
                status: 4,
                parameters: ASK,
                chosen: 1,
                ..Dialog::default()
            };
        }
    }

    fn set_everything(&mut self) {
        for (name, arguments) in [
            ("sceCtrlSetSamplingCycle", &[6000][..]),
            ("sceCtrlSetSamplingMode", &[1]),
            ("sceCtrlSetIdleCancelThreshold", &[20, 30]),
            ("sceKernelSetCompiledSdkVersion", &[0x0606_0010]),
            ("sceDisplayAdjustAccumulatedHcount", &[1000]),
            ("sceImposeSetLanguageMode", &[3, 0]),
            ("scePowerSetClockFrequency", &[300, 300, 150]),
            ("sceAtracReinit", &[3, 1]),
        ] {
            self.make(name, arguments);
        }
    }

    /// A list that fills what the program leaves alone, and stops where more is to come.
    fn stall_list(&mut self) -> u32 {
        let vertices = 0x0100_0000 | SAMPLES & 0xFF_FFFF;
        let mut list = vec![
            // Indices and vertices, somewhere. A palette, and the bones.
            0x1009_0000,
            0x0200_0000 | MUSIC & 0xFF_FFFF,
            vertices,
            0xB000_0000 | SAMPLES & 0xFF_FFF0,
            0xB109_0000,
            0xC400_0010,
            0x2A00_0000,
        ];
        list.extend((0..96).map(|i| 0x2B40_0000 | i << 8));
        // A large box that takes its time, and one that is nowhere near.
        let state = &self.desk.console.bus.ge.state;
        list.extend([
            0x1200_0180,
            0x0700_4000,
            vertices,
            0x0700_0001,
            0x1200_0000 | state.regs[0x12],
        ]);
        let stall = LIST + 4 * list.len() as u32;
        list.extend([0x0F00_0001, 0x0C00_0000]);
        for (i, word) in list.into_iter().enumerate() {
            self.desk.console.write_word(LIST + 4 * i as u32, word);
        }
        let far = [1e30_f32; 3].map(f32::to_le_bytes).concat();
        self.desk.console.write_bytes(SAMPLES, &far);
        self.make("sceGeListEnQueue", &[LIST, stall, u32::MAX, 0])
    }

    /// Hands the console back.
    fn finish(mut self, plays: u32) -> Console {
        // The program was at work when a more important thread came, which lets nobody else run.
        let program = self.desk.console.kernel.first_thread;
        self.desk.become_thread(program);
        assert!(self.desk.console.switch());
        assert_eq!(self.desk.running(), plays);
        self.desk.call("sceKernelSuspendDispatchThread", &[]);
        let c = &mut self.desk.console;
        for (i, byte) in c.bus.scratch.iter_mut().enumerate() {
            *byte = (i / 64) as u8 | 1;
        }
        (c.kernel.pad_before, c.kernel.has_new_pad) = (0x40, true);
        c.kernel.imports[0] = self.import;
        c.find_functions();
        self.desk.console
    }
}

/// Run once for a new version: `cargo test --release -p nostyra-psp write_state -- --ignored`.
#[test]
#[ignore = "writes the fixture of the current version"]
fn write_state_of_this_version() {
    let mut console = console();
    // Into the heavier part, and then until the picture is ready.
    (0..100).for_each(|_| console.run_picture(true));
    while console.first_list().is_some() {
        console.clock += 10 * MICROSECOND;
        console.check_events();
    }
    assert!(
        console.allocate_at(RESERVED[0], RESERVED[1]).is_some(),
        "no room"
    );
    let mut sample = Sample::with(console);
    sample.text(NAME, "sample");
    sample.set_everything();
    let file = sample.open_files();
    sample.make_sound();
    films::open(&mut sample.desk.console, sample.film.len() as u32);
    assert!(sample.film(6) > 0);
    sample.film_sound(2);
    // Some more than it takes.
    films::feed(&mut sample.desk.console, &sample.film, 4);
    sample.open_keyboard();
    let library = {
        sample.desk.console.write_word(ASK + 0x204, 4);
        sample.make("sceFontNewLib", &[ASK + 0x200, WORDS])
    };
    assert_ne!(sample.make("sceFontOpen", &[library, 3, 0, WORDS]), 0);
    sample.make_objects();
    sample.make_calls();
    sample.make("sceIoReadAsync", &[file, WORDS + 0x800, 0x700]);
    let hears = sample.make("sceKernelCreateCallback", &[NAME, GOES_BACK, 8]);
    sample.make("sceIoSetAsyncCallback", &[file, hears, 9]);
    sample.wait("sceIoWaitAsync", &[file, WORDS + 0x40]);
    let list = sample.stall_list();
    sample.write_code(list);
    let list_and_all = [("sceGeListSync", &[list, 0][..]), ("sceGeDrawSync", &[0])];
    for (name, arguments) in list_and_all {
        sample.wait(name, arguments);
    }
    let plays = sample.thread(PLAYS, 0x11);
    sample.desk.console.kernel.gp = 0x0880_8000;
    let mut console = sample.finish(plays);
    // One call that runs, and two more in their order.
    for number in 1..=3 {
        console.interrupt(Interrupt {
            entry: GOES_BACK,
            arguments: [number, 2, 3],
            alarm: 0,
        });
    }
    console.start_interrupt();
    assert!(console.kernel.in_interrupt);

    let path = fixture(VERSION);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create_new(path).unwrap();
    let mut file = flate2::write::GzEncoder::new(file, flate2::Compression::best());
    std::io::Write::write_all(&mut file, &state(&mut console)).unwrap();
    file.finish().unwrap();
}
