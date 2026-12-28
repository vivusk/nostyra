//! The functions a web page calls, for any [`Machine`]. Every core has them beside the
//! libretro ones when it is built for WebAssembly; `apps/launcher/src/player/core-module.ts`
//! is the other side.
#![allow(unsafe_code)]

use crate::host_clock::page_clock;
use crate::web_player::WebPlayer;
use crate::Machine;

#[link(wasm_import_module = "page")]
extern "C" {
    /// Writes `size` bytes at `offset` of file `number` to `to`; false if that failed.
    fn read_file(number: u32, offset: f64, to: *mut u8, size: usize) -> bool;
}

fn read_page_file(number: u32, offset: u64, to: &mut [u8]) -> bool {
    // SAFETY: the page writes the `size` bytes that the slice has, and nothing else.
    unsafe { read_file(number, offset as f64, to.as_mut_ptr(), to.len()) }
}

pub fn new_player<M: Machine>() -> WebPlayer<M> {
    WebPlayer::new(read_page_file)
}

/// Seconds since 1970, in UTC and in the user's time zone.
pub fn set_time(utc: f64, local: f64) {
    page_clock::set_time(utc as i64, local as i64);
}

/// Exports the functions. [`export_libretro_core!`](crate::export_libretro_core) calls it.
#[macro_export]
macro_rules! export_web_player {
    ($machine:ty) => {
        #[allow(unsafe_code)]
        mod exported_web_player {
            use std::cell::RefCell;

            use $crate::web_exports::{new_player, set_time};
            use $crate::web_player::{SavedMemory, WebPlayer};
            use $crate::Outputs;

            #[allow(unused_imports)] // the machine's name may come from there
            use super::*;

            thread_local! {
                static PLAYER: RefCell<WebPlayer<$machine>> = RefCell::new(new_player());
            }

            fn player<R>(run: impl FnOnce(&mut WebPlayer<$machine>) -> R) -> R {
                PLAYER.with_borrow_mut(run)
            }

            #[no_mangle]
            pub extern "C" fn web_buffer(size: usize) -> *mut u8 {
                player(|player| player.buffer(size).as_mut_ptr())
            }

            /// The buffer as it is, to read an answer.
            #[no_mangle]
            pub extern "C" fn web_answer() -> *const u8 {
                player(|player| player.answered().as_ptr())
            }

            #[no_mangle]
            pub extern "C" fn web_describe_core() -> usize {
                player(|player| player.describe_core())
            }

            #[no_mangle]
            pub extern "C" fn web_set_time(utc: f64, local: f64) {
                set_time(utc, local);
            }

            #[no_mangle]
            pub extern "C" fn web_add_file(number: u32, len: f64) {
                player(|player| player.add_file(number, len as u64));
            }

            #[no_mangle]
            pub extern "C" fn web_set_option(name_len: usize) {
                player(|player| player.set_option(name_len));
            }

            #[no_mangle]
            pub extern "C" fn web_start(path_len: usize) -> bool {
                player(|player| player.start(path_len))
            }

            #[no_mangle]
            pub extern "C" fn web_reset() {
                player(|player| player.reset());
            }

            #[no_mangle]
            pub extern "C" fn web_set_pad(
                port: usize,
                buttons: u32,
                left_x: i32,
                left_y: i32,
                right_x: i32,
                right_y: i32,
            ) {
                let sticks = [left_x, left_y, right_x, right_y].map(|axis| axis as i16);
                player(|player| player.set_pad(port, buttons as u16, sticks));
            }

            /// Part of the picture is a touch screen.
            #[no_mangle]
            pub extern "C" fn web_has_pointer() -> bool {
                <$machine as $crate::Machine>::HAS_POINTER
            }

            #[no_mangle]
            pub extern "C" fn web_set_pointer(pressed: bool, x: i32, y: i32) {
                let pointer = pressed.then_some([x as i16, y as i16]);
                player(|player| player.set_pointer(pointer));
            }

            #[no_mangle]
            pub extern "C" fn web_run(video: bool, audio: bool) {
                player(|player| player.run(Outputs { video, audio }));
            }

            #[no_mangle]
            pub extern "C" fn web_fps() -> f64 {
                player(|player| player.av_info().fps)
            }

            #[no_mangle]
            pub extern "C" fn web_sample_rate() -> f64 {
                player(|player| player.av_info().sample_rate)
            }

            #[no_mangle]
            pub extern "C" fn web_aspect_ratio() -> f64 {
                player(|player| player.av_info().aspect_ratio.into())
            }

            #[no_mangle]
            pub extern "C" fn web_picture() -> *const u32 {
                player(|player| player.picture().0.as_ptr())
            }

            #[no_mangle]
            pub extern "C" fn web_picture_width() -> usize {
                player(|player| player.picture().1)
            }

            #[no_mangle]
            pub extern "C" fn web_picture_height() -> usize {
                player(|player| player.picture().2)
            }

            #[no_mangle]
            pub extern "C" fn web_samples() -> *const i16 {
                player(|player| player.samples().as_ptr())
            }

            /// Single values, two for each moment.
            #[no_mangle]
            pub extern "C" fn web_sample_count() -> usize {
                player(|player| player.samples().len())
            }

            #[no_mangle]
            pub extern "C" fn web_read_memory(kind: u32) -> usize {
                SavedMemory::of_number(kind)
                    .map_or(0, |kind| player(|player| player.read_memory(kind)))
            }

            #[no_mangle]
            pub extern "C" fn web_write_memory(kind: u32) -> bool {
                SavedMemory::of_number(kind)
                    .is_some_and(|kind| player(|player| player.write_memory(kind)))
            }

            /// The files that the machine names after the game, counted from 0.
            #[no_mangle]
            pub extern "C" fn web_named_file_name(index: usize) -> usize {
                player(|player| player.named_file_name(index))
            }

            #[no_mangle]
            pub extern "C" fn web_read_named_file(index: usize) -> usize {
                player(|player| player.read_named_file(index))
            }

            #[no_mangle]
            pub extern "C" fn web_write_named_file(index: usize) -> bool {
                player(|player| player.write_named_file(index))
            }

            /// The files that programs on the machine make.
            #[no_mangle]
            pub extern "C" fn web_files_version() -> u32 {
                player(|player| player.files_version())
            }

            #[no_mangle]
            pub extern "C" fn web_read_files() -> usize {
                player(|player| player.read_files())
            }

            #[no_mangle]
            pub extern "C" fn web_write_files() -> bool {
                player(|player| player.write_files())
            }

            #[no_mangle]
            pub extern "C" fn web_save_state() -> usize {
                player(|player| player.save_state())
            }

            #[no_mangle]
            pub extern "C" fn web_load_state() -> bool {
                player(|player| player.load_state())
            }

            #[no_mangle]
            pub extern "C" fn web_take_message() -> usize {
                player(|player| player.take_message())
            }
        }
    };
}
