//! The kit with a toy machine, called the way a frontend does.
#![allow(clippy::unwrap_used, unsafe_code)]

use std::cell::RefCell;
use std::ffi::{c_uint, c_void, CStr};

use crate::frontend::Frontend;
use crate::libretro_types::*;
use crate::*;

struct Toy {
    pads: [u16; 2],
    frames: u32,
    /// Came with version 2.
    extra: u16,
    battery: Vec<u8>,
    /// Lies in the machine itself.
    fast_ram: [u8; 5],
    pixels: [u32; 6],
    samples: Vec<i16>,
}

fn toy(battery: usize) -> Toy {
    Toy {
        pads: [0; 2],
        frames: 0,
        extra: 0,
        battery: vec![0; battery],
        fast_ram: [1, 2, 3, 4, 5],
        pixels: [0; 6],
        samples: Vec::new(),
    }
}

state_fields!(Toy: pads, frames; since 2: extra);

impl SavedState for Toy {
    const VERSION: u32 = 2;
    const MAX_BATTERY_RAM: usize = 8;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTTEST"
    }

    fn battery_ram_size(&self) -> usize {
        self.battery.len()
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, battery_ram: usize) {
        codec.battery_ram(&mut self.battery, battery_ram);
        codec.item(self);
    }
}

impl Machine for Toy {
    const NAME: &'static CStr = c"toy";
    const CORE_VERSION: &'static CStr = c"1";
    const EXTENSIONS: &'static CStr = c"toy";
    const BUTTONS: c_uint = 4;

    fn load(content: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        let battery = match content.data {
            b"game" => 4,
            b"game without a battery" => 0,
            _ => return None,
        };
        (content.path == Some("a.toy")).then(|| toy(battery))
    }

    fn av_info(_: Option<&Self>) -> AvInfo {
        AvInfo {
            width: 2,
            height: 2,
            max_width: 3,
            max_height: 2,
            aspect_ratio: 1.0,
            fps: 60.0,
            sample_rate: 120.0,
        }
    }

    fn device_changed(&mut self, port: usize, device: c_uint) {
        SEEN.with_borrow_mut(|seen| seen.push(format!("port {port} has {device}")));
    }

    fn reset(&mut self) {
        self.frames = 0;
    }

    fn step(&mut self, input: &Input, outputs: Outputs) {
        self.pads = [input.pads[0], input.pads[1]];
        self.frames += 1;
        if outputs.video {
            self.pixels.fill(self.frames);
        }
        self.samples.extend([1, 2, 3, 4]);
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: &self.pixels,
            width: 2,
            height: 2,
            stride: 3,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.samples
    }

    fn memory(&mut self, kind: Memory) -> &mut [u8] {
        match kind {
            Memory::Battery => &mut self.battery,
            _ => &mut [],
        }
    }

    fn memory_place(&mut self, kind: Memory) -> &mut [u8] {
        SEEN.with_borrow_mut(|seen| seen.push("only the place".to_owned()));
        self.memory(kind)
    }

    fn prepare_memory(&mut self, kind: Memory, bytes: std::ops::Range<usize>) {
        SEEN.with_borrow_mut(|seen| seen.push(format!("{kind:?} {bytes:?}")));
    }

    fn memory_map(&mut self, add: &mut dyn FnMut(u32, &mut [u8])) {
        if !self.battery.is_empty() {
            add(0x6000, &mut self.battery);
            add(0xFF80, &mut self.fast_ram);
            add(0x1_0000, &mut []);
        }
    }
}

thread_local! {
    /// Answer to the audio / video question, and what arrived.
    static ENABLED: RefCell<u32> = const { RefCell::new(3) };
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Start, select, length and pointer of every block, for each map that arrived.
    static MAPS: RefCell<Vec<Vec<Block>>> = const { RefCell::new(Vec::new()) };
}

type Block = (usize, usize, usize, *const u8);

unsafe extern "C" fn environment(command: c_uint, data: *mut c_void) -> bool {
    if command == ENV_GET_AUDIO_VIDEO_ENABLE {
        // SAFETY: the kit passes a `u32` with this command.
        unsafe { data.cast::<u32>().write(ENABLED.with_borrow(|e| *e)) };
    }
    if command == ENV_SET_MEMORY_MAPS {
        // SAFETY: the kit passes a map with this command, and it holds that many descriptors.
        let blocks = unsafe {
            let map = &*data.cast::<MemoryMap>();
            std::slice::from_raw_parts(map.descriptors, map.num_descriptors as usize)
        };
        let block = |d: &MemoryDescriptor| (d.start, d.select, d.len, d.ptr.cast_const().cast());
        MAPS.with_borrow_mut(|maps| maps.push(blocks.iter().map(block).collect()));
    }
    command != ENV_GET_SYSTEM_DIRECTORY
}

unsafe extern "C" fn video(data: *const c_void, width: c_uint, height: c_uint, pitch: usize) {
    let kind = if data.is_null() { "same" } else { "new" };
    SEEN.with_borrow_mut(|seen| seen.push(format!("{kind} {width}x{height} {pitch}")));
}

unsafe extern "C" fn audio(_: *const i16, frames: usize) -> usize {
    SEEN.with_borrow_mut(|seen| seen.push(format!("audio {frames}")));
    frames
}

/// Button 2 of the first port and button 3 of the second; more than the toy asks for.
unsafe extern "C" fn input_state(port: c_uint, _: c_uint, _: c_uint, id: c_uint) -> i16 {
    i16::from(id == port + 2 || id == 9)
}

fn frontend() -> Frontend<Toy> {
    let mut frontend = Frontend::new();
    frontend.set_environment(Some(environment));
    frontend.set_video(Some(video));
    frontend.set_audio(Some(audio));
    frontend.set_input_state(Some(input_state));
    frontend
}

fn load(frontend: &mut Frontend<Toy>, data: &[u8]) -> bool {
    let game = GameInfo {
        path: c"a.toy".as_ptr(),
        data: data.as_ptr().cast(),
        size: data.len(),
        meta: std::ptr::null(),
    };
    // SAFETY: everything in `game` outlives the call.
    unsafe { frontend.load_game(&game) }
}

fn run(frontend: &mut Frontend<Toy>, enabled: u32) -> Vec<String> {
    ENABLED.set(enabled);
    frontend.run();
    SEEN.take()
}

#[test]
fn plays_a_game_through_the_frontend() {
    let mut frontend = frontend();
    assert!(run(&mut frontend, 3).is_empty());
    assert!(!load(&mut frontend, b"other"));
    assert!(load(&mut frontend, b"game"));
    assert_eq!(run(&mut frontend, 3), ["new 2x2 12", "audio 2"]);
    assert_eq!(run(&mut frontend, 0), ["same 2x2 12"]);
    // Samples of the silent frame are gone.
    assert_eq!(run(&mut frontend, 2), ["same 2x2 12", "audio 2"]);
    assert_eq!(frontend.memory(MEMORY_SAVE_RAM).1, 4);
    assert!(frontend.memory(MEMORY_RTC).0.is_null());
    assert!(frontend.memory(MEMORY_SAVE_FILE).0.is_null(), "no file");
    let mut state = vec![0u8; frontend.state_size()];
    // SAFETY: a buffer of that size.
    assert!(unsafe { frontend.save_state(state.as_mut_ptr().cast(), state.len()) });
    // Battery RAM, then the pads: only the buttons the machine asked for.
    assert_eq!(state[20..24], [4, 0, 8, 0]);
    frontend.unload_game();
    assert_eq!(frontend.state_size(), 0);
}

#[test]
fn a_machine_hears_of_other_devices_once() {
    let mut frontend = frontend();
    frontend.set_device(1, 517);
    assert!(load(&mut frontend, b"game"));
    assert_eq!(SEEN.take(), ["port 1 has 517"], "set before the start");
    for device in [517, DEVICE_JOYPAD, DEVICE_JOYPAD, 517, 0] {
        frontend.set_device(0, device);
    }
    frontend.set_device(MAX_PORTS as c_uint, 517);
    let events = [517, 1, 517, 0].map(|device| format!("port 0 has {device}"));
    assert_eq!(SEEN.take(), events);
    // A state is no reason to say it again; the machine it was made with had its own.
    let mut state = vec![0u8; frontend.state_size()];
    // SAFETY: a buffer of that size.
    unsafe {
        assert!(frontend.save_state(state.as_mut_ptr().cast(), state.len()));
        assert!(frontend.load_state(state.as_ptr().cast(), state.len()));
    }
    assert!(!run(&mut frontend, 3)
        .iter()
        .any(|seen| seen.contains("has")));
    // Machines that start from the beginning have the usual controllers.
    let others = ["port 0 has 0", "port 1 has 517"];
    frontend.reset();
    assert_eq!(SEEN.take(), others);
    frontend.unload_game();
    assert!(load(&mut frontend, b"game"));
    assert_eq!(SEEN.take(), others);
    frontend.deinit();
    assert!(load(&mut frontend, b"game"));
    assert_eq!(SEEN.take(), [""; 0]);
}

#[test]
fn the_memory_map_points_into_the_loaded_machine() {
    let mut frontend = frontend();
    assert!(!load(&mut frontend, b"other"));
    assert_eq!(MAPS.take(), [[]; 0]);
    assert!(load(&mut frontend, b"game"));
    let maps = MAPS.take();
    assert_eq!(maps.len(), 1);
    // Four bytes, and five in a place for eight; the empty block is left out.
    let [battery, fast_ram] = maps[0][..] else {
        panic!("{} blocks", maps[0].len());
    };
    assert_eq!(
        (battery.0, battery.1, battery.2),
        (0x6000, usize::MAX - 3, 4)
    );
    assert_eq!(battery.3, frontend.memory(MEMORY_SAVE_RAM).0.cast());
    assert_eq!(
        (fast_ram.0, fast_ram.1, fast_ram.2),
        (0xFF80, usize::MAX - 7, 5)
    );
    // Taken where the machine is now, not where it was made.
    // SAFETY: the machine is still loaded.
    let bytes = unsafe { std::slice::from_raw_parts(fast_ram.3, fast_ram.2) };
    assert_eq!(bytes, [1, 2, 3, 4, 5]);

    // A machine without a map sends none.
    assert!(load(&mut frontend, b"game without a battery"));
    assert_eq!(MAPS.take(), [[]; 0]);
}

#[test]
fn states_survive_new_versions_and_other_battery_sizes() {
    let mut old = toy(4);
    (old.frames, old.extra) = (7, 9);
    old.battery.fill(5);
    let mut state = vec![0; old.state_size()];
    assert!(old.save_state(&mut state));

    let mut now = toy(2);
    assert!(now.load_state(&state));
    assert_eq!(
        (now.frames, now.extra, &now.battery[..]),
        (7, 9, &[5, 5][..])
    );

    // The same as version 1 wrote it: without the last field.
    state[8] = 1;
    state.truncate(state.len() - 2);
    assert!(now.load_state(&state));
    assert_eq!((now.frames, now.extra), (7, 0));
}

#[test]
fn damaged_states_are_refused() {
    let mut machine = toy(4);
    machine.frames = 3;
    let mut good = vec![0; machine.state_size()];
    assert!(!machine.save_state(&mut good[1..]));
    assert!(machine.save_state(&mut good));
    machine.frames = 8;
    let refused = |machine: &mut Toy, at: usize, value: u8| {
        let mut bad = good.clone();
        bad[at] = value;
        !machine.load_state(&bad)
    };
    // The tag, a later version, version 0, too much battery RAM.
    for (at, value) in [(0, 0), (8, 3), (8, 0), (12, 9)] {
        assert!(refused(&mut machine, at, value), "byte {at}");
    }
    assert!(!machine.load_state(&good[..good.len() - 1]));
    assert!(!machine.load_state(&[]));
    assert_eq!(machine.frames, 8);
    assert!(machine.load_state(&good));
    assert_eq!(machine.frames, 3);
}

#[test]
fn the_fingerprint_tells_versions_apart() {
    let fingerprint = |version| {
        let mut codec = StateCodec::describe(version);
        toy(4).sync_state(&mut codec, 4);
        codec.fingerprint()
    };
    assert_eq!(fingerprint(2), fingerprint(2));
    assert_ne!(fingerprint(1), fingerprint(2));
}

#[test]
fn a_frontend_can_prepare_a_part_of_the_memory() {
    let mut frontend = frontend();
    assert!(frontend.memory_place(MEMORY_SAVE_RAM).data.is_null());
    frontend.prepare_memory(MEMORY_SAVE_RAM, 0, 4);
    assert!(load(&mut frontend, b"game"));
    SEEN.take();
    let (data, size) = frontend.memory(MEMORY_SAVE_RAM);
    assert_eq!(SEEN.take(), [""; 0]);
    let place = frontend.memory_place(MEMORY_SAVE_RAM);
    assert_eq!((place.data, place.size), (data, size));
    assert_eq!(SEEN.take(), ["only the place"]);
    // Only what there is of it.
    let mut prepared = |offset, length| {
        frontend.prepare_memory(MEMORY_SAVE_RAM, offset, length);
        SEEN.take().split_off(1)
    };
    assert_eq!(prepared(1, 2), ["Battery 1..3"]);
    assert_eq!(prepared(3, usize::MAX), ["Battery 3..4"]);
    assert_eq!(prepared(4, 1), [""; 0]);
    assert_eq!(prepared(0, 0), [""; 0]);
    frontend.prepare_memory(MEMORY_SAVE_FILE, 0, 1);
    assert_eq!(SEEN.take(), [""; 0]);
}
