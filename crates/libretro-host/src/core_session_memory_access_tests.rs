//! Reading a core's memory without waiting for all of it: only with cores that offer it.

use std::ffi::{c_char, c_uint, c_void};

use crate::core_library_loader::{CoreLibrary, MemoryPlace, PreparedMemory};
use crate::core_session_hw_render::fake_core_tests::{fake_core, start_core};
use crate::hw_render_test_fakes::{log, log_take, serial, FakeProvider};

static mut RAM: [u8; 8] = [0; 8];

unsafe extern "C" fn data(id: c_uint) -> *mut c_void {
    log("everything");
    if id == 2 {
        (&raw mut RAM).cast()
    } else {
        std::ptr::null_mut()
    }
}
unsafe extern "C" fn size(id: c_uint) -> usize {
    usize::from(id == 2) * 8
}
unsafe extern "C" fn place(id: c_uint) -> MemoryPlace {
    let data = if id == 2 {
        (&raw mut RAM).cast()
    } else {
        std::ptr::null_mut()
    };
    // SAFETY: a plain function of this file.
    let size = unsafe { size(id) };
    MemoryPlace { data, size }
}
unsafe extern "C" fn prepare(id: c_uint, offset: usize, length: usize) {
    log(format!("prepare {id} {offset} {length}"));
}

fn core(prepared_memory: Option<PreparedMemory>) -> CoreLibrary {
    CoreLibrary {
        get_memory_data: data,
        get_memory_size: size,
        prepared_memory,
        ..fake_core()
    }
}

#[test]
fn a_core_can_prepare_its_memory_until_it_is_closed() {
    let _serial = serial();
    let memory = PreparedMemory { place, prepare };
    let session = start_core(core(Some(memory)), &FakeProvider::default()).expect("loads");
    log_take();
    let found = session.memory_place(2).expect("has memory");
    assert_eq!(session.memory_place(0), None);
    let preparer = session.memory_preparer().expect("can prepare");
    preparer(2, 3, 4);
    assert_eq!(log_take(), ["prepare 2 3 4"], "nothing waits for all of it");
    assert_eq!(session.memory_info(2), Some(found));
    assert_eq!(log_take(), ["everything"]);
    drop(session);
    let end = log_take();
    preparer(2, 3, 4);
    assert_eq!(log_take(), [""; 0], "after {end:?}");
}

#[test]
fn other_cores_are_asked_as_before() {
    let _serial = serial();
    let session = start_core(core(None), &FakeProvider::default()).expect("loads");
    log_take();
    assert!(session.memory_preparer().is_none());
    assert_eq!(session.memory_place(2), session.memory_info(2));
    assert_eq!(session.memory_place(0), None);
    assert_eq!(log_take(), ["everything"; 3]);
}

static mut CARDS: [[u8; 2]; 3] = [[1; 2], [2; 2], [3; 2]];

unsafe extern "C" fn card(id: c_uint) -> *mut c_void {
    match id {
        0x100 | 0x200 | 0x300 => (&raw mut CARDS)
            .cast::<[u8; 2]>()
            .wrapping_add(id as usize / 0x100 - 1)
            .cast(),
        _ => std::ptr::null_mut(),
    }
}
unsafe extern "C" fn card_size(id: c_uint) -> usize {
    // SAFETY: a plain function of this file.
    usize::from(!unsafe { card(id) }.is_null()) * 2
}
/// The second one could not be read.
unsafe extern "C" fn card_name(index: c_uint, text: *mut c_char, size: usize) -> bool {
    let name = [c"first", c"", c"third"][index as usize].to_bytes_with_nul();
    assert!(name.len() <= size);
    // SAFETY: there is room for it.
    unsafe { std::ptr::copy_nonoverlapping(name.as_ptr().cast(), text, name.len()) };
    index != 1
}

#[test]
fn files_that_a_core_writes_itself_have_names() {
    let _serial = serial();
    let cards = |save_file_name| CoreLibrary {
        get_memory_data: card,
        get_memory_size: card_size,
        save_file_name,
        ..fake_core()
    };
    let mut session = start_core(cards(Some(card_name)), &FakeProvider::default()).expect("loads");
    let expected: [(String, &[u8]); 2] = [("first".into(), &[1; 2]), ("third".into(), &[3; 2])];
    assert_eq!(session.own_save_files(), expected);
    drop(session);
    let mut session = start_core(cards(None), &FakeProvider::default()).expect("loads");
    assert!(session.own_save_files().is_empty(), "a core of others");
}
