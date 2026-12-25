//! Reading a core's memory without waiting for all of it: only with cores that offer it.

use std::ffi::{c_uint, c_void};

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
