//! The parts of the kit that only machines with discs use, through the exported functions.
#![allow(clippy::unwrap_used, unsafe_code)]

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_uint, c_void, CStr, CString};
use std::path::Path;

use crate::libretro_types::*;
use crate::*;

struct Player {
    game: String,
    disc: usize,
    is_open: bool,
    card: [u8; 4],
    second_card: [u8; 2],
    input: [i16; 4],
    fps: f64,
    message: Option<String>,
    samples: Vec<i16>,
}

state_fields!(Player: card);

impl SavedState for Player {
    const VERSION: u32 = 1;
    const MAX_BATTERY_RAM: usize = 0;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTDISC"
    }

    fn battery_ram_size(&self) -> usize {
        0
    }

    fn accepts(&mut self, fields: &[u8]) -> bool {
        let is_fine = fields[0] != 99;
        if !is_fine {
            self.message = Some("another disc".into());
        }
        is_fine
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, _: usize) {
        codec.item(self);
    }
}

impl DiscDrive for Player {
    fn count(&self) -> usize {
        2
    }
    fn index(&self) -> usize {
        self.disc
    }
    fn select(&mut self, index: usize) -> bool {
        let is_possible = self.is_open && index < 2;
        if is_possible {
            self.disc = index;
        }
        is_possible
    }
    fn is_open(&self) -> bool {
        self.is_open
    }
    fn set_open(&mut self, open: bool) {
        self.is_open = open;
    }
    fn label(&self, index: usize) -> Option<String> {
        (index < 2).then(|| format!("{} {index}", self.game))
    }
}

impl Machine for Player {
    const NAME: &'static CStr = c"player";
    const CORE_VERSION: &'static CStr = c"1";
    const EXTENSIONS: &'static CStr = c"disc";
    const BUTTONS: c_uint = 1;
    const LOADS_BY_PATH: bool = true;
    const HAS_STICKS: bool = true;
    const HAS_TRIGGERS: bool = true;
    const HAS_POINTER: bool = true;
    const HAS_RUMBLE: bool = true;
    const HAS_DISCS: bool = true;
    const CHANGES_FRAME_RATE: bool = true;
    const OPTIONS: &'static [(&'static CStr, &'static CStr)] = &[(c"color", c"Color; red|blue")];
    const OPTIONS_CHANGE: bool = true;

    fn load(_: &Content<'_>, _: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<Self> {
        None
    }

    fn start(startup: &Startup<'_>) -> Result<Self, String> {
        assert!(startup.content.data.is_empty());
        assert_eq!((startup.option)(c"color").as_deref(), Some("blue"));
        match startup.content.path {
            Some("/a.disc") => Ok(Self {
                game: "a".into(),
                disc: 0,
                is_open: false,
                card: [1; 4],
                second_card: [5; 2],
                input: [0; 4],
                fps: 60.0,
                message: None,
                samples: Vec::new(),
            }),
            _ => Err("no such disc".into()),
        }
    }

    fn av_info(machine: Option<&Self>) -> AvInfo {
        AvInfo {
            width: 1,
            height: 1,
            max_width: 1,
            max_height: 1,
            aspect_ratio: 1.0,
            fps: machine.map_or(60.0, |machine| machine.fps),
            sample_rate: 60.0,
        }
    }

    fn options_changed(&mut self, option: &dyn Fn(&CStr) -> Option<String>) {
        see(format!("now {}", option(c"color").unwrap()));
    }

    fn set_save_directory(&mut self, directory: &Path) {
        TOLD.set(Some(directory.to_owned()));
    }

    fn reset(&mut self) {}

    fn step(&mut self, input: &Input, _: Outputs) {
        self.input = input.sticks[1];
        let triggers = input.triggers[1];
        self.message = input
            .pointer
            .map(|at| format!("pressed at {at:?} with {triggers:?}"));
        self.card[3] = self.card[3].saturating_add(u8::from(self.is_open));
        self.second_card[0] += u8::from(input.pointer.is_some());
        self.fps = if self.disc == 0 { 60.0 } else { 50.0 };
    }

    fn picture(&mut self) -> Picture<'_> {
        Picture {
            pixels: &[0],
            width: 1,
            height: 1,
            stride: 1,
        }
    }

    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.samples
    }

    fn memory(&mut self, _: Memory) -> &mut [u8] {
        &mut []
    }

    fn message(&mut self) -> Option<String> {
        self.message.take()
    }

    fn save_file(&mut self) -> Option<(&'static str, &mut [u8])> {
        Some(("card", &mut self.card))
    }

    fn save_file_name(&self) -> Option<String> {
        Some(format!("card of {}", self.game))
    }

    fn more_save_files(&mut self) -> Vec<(String, &mut [u8])> {
        let name = |number: u32| format!("card {number} of {}", self.game);
        vec![(name(2), &mut self.second_card[..]), (name(3), &mut [])]
    }

    fn discs(&mut self) -> Option<&mut dyn DiscDrive> {
        Some(self)
    }

    fn rumble(&self) -> [[u16; 2]; MAX_PORTS] {
        let mut rumble = [[0; 2]; MAX_PORTS];
        rumble[1] = [self.input[0].unsigned_abs(), self.disc as u16];
        rumble
    }
}

export_libretro_core!(Player);
use exported_libretro_core::*;

thread_local! {
    /// The save directory, as the machine was told.
    static TOLD: std::cell::Cell<Option<std::path::PathBuf>> = const { std::cell::Cell::new(None) };
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static DISCS: RefCell<Option<&'static DiskControl>> = const { RefCell::new(None) };
    static HAS_NEW_OPTIONS: Cell<bool> = const { Cell::new(false) };
    static IS_PRESSED: Cell<bool> = const { Cell::new(false) };
    static SAVES: RefCell<CString> = RefCell::new(CString::default());
}

fn see(text: String) {
    SEEN.with_borrow_mut(|seen| seen.push(text));
}

unsafe extern "C" fn set_rumble(port: c_uint, motor: c_uint, strength: u16) -> bool {
    see(format!("rumble {port} {motor} {strength}"));
    true
}

unsafe extern "C" fn environment(command: c_uint, data: *mut c_void) -> bool {
    // SAFETY: the kit passes what libretro.h documents for each command.
    unsafe {
        match command {
            ENV_SET_PIXEL_FORMAT => {}
            ENV_SET_VARIABLES => {
                let first = &*data.cast::<Variable>();
                let last = &*data.cast::<Variable>().add(1);
                assert_eq!(CStr::from_ptr(first.key), c"color");
                assert!(last.key.is_null());
            }
            ENV_GET_VARIABLE => (*data.cast::<Variable>()).value = c"blue".as_ptr(),
            ENV_GET_VARIABLE_UPDATE => data.cast::<bool>().write(HAS_NEW_OPTIONS.take()),
            ENV_GET_DISK_CONTROL_VERSION => data.cast::<c_uint>().write(1),
            ENV_SET_DISK_CONTROL_EXT => DISCS.set(Some(&*data.cast::<DiskControl>())),
            ENV_GET_SAVE_DIRECTORY => {
                let path = SAVES.with_borrow(|path| path.as_ptr());
                data.cast::<*const c_char>().write(path);
            }
            ENV_GET_RUMBLE_INTERFACE => {
                (*data.cast::<RumbleInterface>()).set_state = Some(set_rumble);
            }
            ENV_SET_MESSAGE => {
                let text = CStr::from_ptr((*data.cast::<Message>()).text);
                see(text.to_str().unwrap().into());
            }
            ENV_SET_SYSTEM_AV_INFO => {
                see(format!("fps {}", (*data.cast::<SystemAvInfo>()).timing.fps));
            }
            _ => return false,
        }
    }
    true
}

unsafe extern "C" fn input_state(port: c_uint, device: c_uint, stick: c_uint, axis: c_uint) -> i16 {
    if device == DEVICE_ANALOG {
        (100 * port + 10 * stick + axis) as i16
    } else if device == DEVICE_POINTER && port == 0 {
        [11, -22, IS_PRESSED.get().into()][axis as usize]
    } else {
        0
    }
}

fn load(path: &CStr) -> bool {
    let game = GameInfo {
        path: path.as_ptr(),
        data: std::ptr::null(),
        size: 0,
        meta: std::ptr::null(),
    };
    // SAFETY: everything in `game` outlives the call.
    unsafe { retro_load_game(&game) }
}

fn save_file_name(index: c_uint) -> Option<String> {
    let mut name = [1 as c_char; 64];
    // SAFETY: a buffer of that size, which holds a C string if the answer is yes.
    unsafe {
        let is_there = nostyra_save_file_name(index, name.as_mut_ptr(), name.len());
        is_there.then(|| CStr::from_ptr(name.as_ptr()).to_str().unwrap().into())
    }
}

fn run(frames: usize) {
    for _ in 0..frames {
        retro_run();
    }
}

/// One test: the exported functions share one core.
#[test]
fn a_machine_with_discs_uses_everything_the_frontend_offers() {
    let folder = std::env::temp_dir().join(format!("nostyra-core-kit-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    SAVES.set(CString::new(folder.to_str().unwrap()).unwrap());
    retro_set_environment(Some(environment));
    retro_set_input_state(Some(input_state));
    let mut info = SystemInfo {
        library_name: std::ptr::null(),
        library_version: std::ptr::null(),
        valid_extensions: std::ptr::null(),
        need_fullpath: false,
        block_extract: false,
    };
    // SAFETY: a structure of that type.
    unsafe { retro_get_system_info(&mut info) };
    assert!(info.need_fullpath);

    assert!(!load(c"/b.disc"));
    assert_eq!(SEEN.take(), ["no such disc"]);
    assert!(load(c"/a.disc"));
    run(200);
    assert_eq!(SEEN.take(), ["rumble 1 0 100"]);
    assert_eq!(TOLD.take().as_deref(), Some(folder.as_path()));
    let card = folder.join("card of a");
    let data = retro_get_memory_data(MEMORY_SAVE_FILE).cast::<[u8; 4]>();
    assert_eq!(retro_get_memory_size(MEMORY_SAVE_FILE), 4);
    // SAFETY: a block of that size in the loaded machine.
    assert_eq!(unsafe { *data }, [1; 4]);
    assert!(!Path::new(&card).exists(), "nothing has changed");
    let names = || [0, 1, 2, 3].map(save_file_name);
    let named = |number| Some(format!("card {number} of a"));
    assert_eq!(
        names(),
        [Some("card of a".into()), named(2), named(3), None]
    );
    let second = retro_get_memory_data(2 * MEMORY_SAVE_FILE).cast::<[u8; 2]>();
    assert_eq!(retro_get_memory_size(2 * MEMORY_SAVE_FILE), 2);
    // SAFETY: a block of that size in the loaded machine.
    assert_eq!(unsafe { *second }, [5; 2]);
    // The third is empty, there is no fourth, and others are none of ours.
    for id in [3, 4, 5].map(|n| n * MEMORY_SAVE_FILE) {
        assert!(retro_get_memory_data(id).is_null());
    }
    assert!(retro_get_memory_data(MEMORY_SAVE_FILE + 1).is_null());
    let mut short = [1 as c_char; 9];
    // SAFETY: a buffer of that size.
    assert!(!unsafe { nostyra_save_file_name(0, short.as_mut_ptr(), short.len()) });
    // SAFETY: nowhere to write to.
    assert!(!unsafe { nostyra_save_file_name(0, std::ptr::null_mut(), 99) });

    IS_PRESSED.set(true);
    run(1);
    IS_PRESSED.set(false);
    run(1);
    assert_eq!(SEEN.take(), ["pressed at [11, -22] with [132, 133]"]);

    HAS_NEW_OPTIONS.set(true);
    run(3);
    assert_eq!(SEEN.take(), ["now blue"], "once");

    let discs = DISCS.take().unwrap();
    assert_eq!((discs.get_num_images)(), 2);
    assert!(!(discs.set_image_index)(1), "closed");
    assert!((discs.set_eject_state)(true) && (discs.get_eject_state)());
    run(1);
    assert!((discs.set_image_index)(1) && !(discs.set_image_index)(2));
    assert!((discs.set_eject_state)(false));
    assert_eq!((discs.get_image_index)(), 1);
    let mut label = [1 as c_char; 8];
    let get_label = discs.get_image_label.unwrap();
    // SAFETY: a buffer of the size that goes along, or a smaller one.
    unsafe {
        assert!(get_label(1, label.as_mut_ptr(), label.len()));
        assert_eq!(CStr::from_ptr(label.as_ptr()), c"a 1");
        assert!(!get_label(1, label.as_mut_ptr(), 3));
        assert!(!get_label(2, label.as_mut_ptr(), label.len()));
    }
    run(200);
    assert_eq!(SEEN.take(), ["fps 50", "rumble 1 1 1"]);
    assert_eq!(std::fs::read(&card).unwrap(), [1, 1, 1, 2]);
    let second_card = folder.join("card 2 of a");
    assert_eq!(std::fs::read(&second_card).unwrap(), [6, 5]);
    assert!(!folder.join("card 3 of a").exists());

    // A refused state says why, and changes nothing.
    let mut state = vec![0u8; retro_serialize_size()];
    // SAFETY: a buffer of that size.
    unsafe {
        assert!(retro_serialize(state.as_mut_ptr().cast(), state.len()));
        assert!(retro_unserialize(state.as_ptr().cast(), state.len()));
        state[16] = 99;
        assert!(!retro_unserialize(state.as_ptr().cast(), state.len()));
    }
    assert_eq!(SEEN.take(), ["another disc"]);
    (discs.set_eject_state)(true);
    run(1);
    IS_PRESSED.set(true);
    run(1);
    IS_PRESSED.set(false);
    SEEN.take();
    retro_unload_game();
    assert_eq!(SEEN.take(), ["rumble 1 0 0", "rumble 1 1 0"]);
    assert_eq!(std::fs::read(&second_card).unwrap(), [7, 5]);
    assert_eq!(std::fs::read(&card).unwrap(), [1, 1, 1, 4]);
    assert!(!folder.join("card of a.tmp").exists());

    // The file comes back, and one that is not understood is left alone.
    assert!(load(c"/a.disc"));
    retro_unload_game();
    assert_eq!(std::fs::read(&card).unwrap(), [1, 1, 1, 4]);
    assert_eq!(std::fs::read(&second_card).unwrap(), [7, 5]);
    std::fs::write(&card, [7; 5]).unwrap();
    assert!(load(c"/a.disc"));
    assert!(SEEN.take()[0].contains("card of a cannot be read"));
    assert_eq!(names()[..2], [None, named(2)], "it is not the core's");
    (discs.set_eject_state)(true);
    run(130);
    retro_deinit();
    assert_eq!(std::fs::read(&card).unwrap(), [7; 5]);
    std::fs::remove_dir_all(&folder).unwrap();
}
