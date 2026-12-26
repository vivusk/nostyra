//! The C functions of a core.

/// Exports a [`Machine`](crate::Machine) as a libretro core. Call it once, in the library
/// that becomes the core: the functions have fixed C names.
#[macro_export]
macro_rules! export_libretro_core {
    ($machine:ty) => {
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        $crate::export_web_player!($machine);

        #[allow(unsafe_code)]
        mod exported_libretro_core {
            use std::ffi::{c_char, c_uint, c_void};
            use std::sync::{Mutex, MutexGuard, PoisonError};

            use $crate::frontend::{Frontend, MemoryPlace};
            use $crate::libretro_types::*;

            #[allow(unused_imports)] // the machine's name may come from there
            use super::*;

            static CORE: Mutex<Frontend<$machine>> = Mutex::new(Frontend::new());

            fn core() -> MutexGuard<'static, Frontend<$machine>> {
                CORE.lock().unwrap_or_else(PoisonError::into_inner)
            }

            #[no_mangle]
            pub extern "C" fn retro_api_version() -> c_uint {
                API_VERSION
            }

            #[no_mangle]
            pub extern "C" fn retro_init() {}

            #[no_mangle]
            pub extern "C" fn retro_deinit() {
                core().deinit();
            }

            #[no_mangle]
            pub extern "C" fn retro_set_environment(callback: Option<EnvironmentFn>) {
                let mut core = core();
                core.set_environment(callback);
                core.offer_discs(&DISK_CONTROL);
            }

            #[no_mangle]
            pub extern "C" fn retro_set_video_refresh(callback: Option<VideoFn>) {
                core().set_video(callback);
            }

            /// Unused: samples always go out in batches.
            #[no_mangle]
            pub extern "C" fn retro_set_audio_sample(_callback: Option<AudioFn>) {}

            #[no_mangle]
            pub extern "C" fn retro_set_audio_sample_batch(callback: Option<AudioBatchFn>) {
                core().set_audio(callback);
            }

            #[no_mangle]
            pub extern "C" fn retro_set_input_poll(callback: Option<InputPollFn>) {
                core().set_input_poll(callback);
            }

            #[no_mangle]
            pub extern "C" fn retro_set_input_state(callback: Option<InputStateFn>) {
                core().set_input_state(callback);
            }

            #[no_mangle]
            pub extern "C" fn retro_set_controller_port_device(port: c_uint, device: c_uint) {
                core().set_device(port, device);
            }

            /// # Safety
            /// `info` must be null or point to a writable `retro_system_info`.
            #[no_mangle]
            pub unsafe extern "C" fn retro_get_system_info(info: *mut SystemInfo) {
                if !info.is_null() {
                    // SAFETY: not null, and valid for writes by this function's contract.
                    unsafe { info.write(Frontend::<$machine>::system_info()) };
                }
            }

            /// # Safety
            /// `info` must be null or point to a writable `retro_system_av_info`.
            #[no_mangle]
            pub unsafe extern "C" fn retro_get_system_av_info(info: *mut SystemAvInfo) {
                if !info.is_null() {
                    // SAFETY: not null, and valid for writes by this function's contract.
                    unsafe { info.write(core().av_info()) };
                }
            }

            /// # Safety
            /// `game` must be null or point to a `retro_game_info` whose `data` holds
            /// `size` bytes and whose `path` is null or a C string.
            #[no_mangle]
            pub unsafe extern "C" fn retro_load_game(game: *const GameInfo) -> bool {
                // SAFETY: the same contract.
                unsafe { core().load_game(game) }
            }

            #[no_mangle]
            pub extern "C" fn retro_load_game_special(
                _kind: c_uint,
                _games: *const GameInfo,
                _count: usize,
            ) -> bool {
                false
            }

            #[no_mangle]
            pub extern "C" fn retro_unload_game() {
                core().unload_game();
            }

            #[no_mangle]
            pub extern "C" fn retro_reset() {
                core().reset();
            }

            #[no_mangle]
            pub extern "C" fn retro_run() {
                core().run();
            }

            #[no_mangle]
            pub extern "C" fn retro_serialize_size() -> usize {
                core().state_size()
            }

            /// # Safety
            /// `data` must be null or valid for reads and writes of `size` bytes.
            #[no_mangle]
            pub unsafe extern "C" fn retro_serialize(data: *mut c_void, size: usize) -> bool {
                // SAFETY: the same contract.
                unsafe { core().save_state(data, size) }
            }

            /// # Safety
            /// `data` must be null or valid for reads of `size` bytes.
            #[no_mangle]
            pub unsafe extern "C" fn retro_unserialize(data: *const c_void, size: usize) -> bool {
                // SAFETY: the same contract.
                unsafe { core().load_state(data, size) }
            }

            #[no_mangle]
            pub extern "C" fn retro_cheat_reset() {}

            #[no_mangle]
            pub extern "C" fn retro_cheat_set(_: c_uint, _: bool, _: *const c_char) {}

            #[no_mangle]
            pub extern "C" fn retro_get_region() -> c_uint {
                core().region()
            }

            /// The pointer stays valid until the game is unloaded: the block never moves.
            #[no_mangle]
            pub extern "C" fn retro_get_memory_data(id: c_uint) -> *mut c_void {
                core().memory(id).0
            }

            #[no_mangle]
            pub extern "C" fn retro_get_memory_size(id: c_uint) -> usize {
                core().memory(id).1
            }

            // Two of the functions that libretro does not have, for a frontend that reads a few
            // bytes after every frame. It looks for both by name and does without them where
            // a core has none.

            /// `retro_get_memory_data` and `retro_get_memory_size`, but what is in the memory
            /// may be out of date, except for what `nostyra_prepare_memory` was called for
            /// since the last frame.
            #[no_mangle]
            pub extern "C" fn nostyra_memory_place(id: c_uint) -> MemoryPlace {
                core().memory_place(id)
            }

            /// Has so many bytes from `offset` on up to date in the memory.
            #[no_mangle]
            pub extern "C" fn nostyra_prepare_memory(id: c_uint, offset: usize, length: usize) {
                core().prepare_memory(id, offset, length);
            }

            /// The name of a file that the core reads and writes by itself, counted from 0. Its
            /// memory is `retro_get_memory_data((index + 1) << 8)`. False if there is no such
            /// file, or the core leaves it alone because it could not read it.
            ///
            /// # Safety
            /// `text` must be null or valid for writes of `size` bytes.
            #[no_mangle]
            pub unsafe extern "C" fn nostyra_save_file_name(
                index: c_uint,
                text: *mut c_char,
                size: usize,
            ) -> bool {
                // SAFETY: the same contract.
                unsafe { core().write_save_file_name(index, text, size) }
            }

            // Offered to the frontend by machines with discs.
            static DISK_CONTROL: DiskControl = DiskControl {
                set_eject_state,
                get_eject_state,
                get_image_index,
                set_image_index,
                get_num_images,
                replace_image_index,
                add_image_index,
                set_initial_image: None,
                get_image_path: None,
                get_image_label: Some(get_image_label),
            };

            extern "C" fn set_eject_state(ejected: bool) -> bool {
                core().set_disc_drive_open(ejected)
            }

            extern "C" fn get_eject_state() -> bool {
                core().discs().is_some_and(|discs| discs.is_open())
            }

            extern "C" fn get_image_index() -> c_uint {
                core().discs().map_or(0, |discs| discs.index() as c_uint)
            }

            extern "C" fn set_image_index(index: c_uint) -> bool {
                core()
                    .discs()
                    .is_some_and(|discs| discs.select(index as usize))
            }

            extern "C" fn get_num_images() -> c_uint {
                core().discs().map_or(0, |discs| discs.count() as c_uint)
            }

            /// The list of discs is fixed.
            unsafe extern "C" fn replace_image_index(_: c_uint, _: *const GameInfo) -> bool {
                false
            }

            extern "C" fn add_image_index() -> bool {
                false
            }

            /// # Safety
            /// `text` must be null or valid for writes of `size` bytes.
            unsafe extern "C" fn get_image_label(
                index: c_uint,
                text: *mut c_char,
                size: usize,
            ) -> bool {
                // SAFETY: the same contract.
                unsafe { core().disc_label(index, text, size) }
            }
        }
    };
}
