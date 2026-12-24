//! The C functions of a core.

/// Exports a [`Machine`](crate::Machine) as a libretro core. Call it once, in the library
/// that becomes the core: the functions have fixed C names.
#[macro_export]
macro_rules! export_libretro_core {
    ($machine:ty) => {
        #[allow(unsafe_code)]
        mod exported_libretro_core {
            use std::ffi::{c_char, c_uint, c_void};
            use std::sync::{Mutex, MutexGuard, PoisonError};

            use $crate::frontend::Frontend;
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
                core().set_environment(callback);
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
        }
    };
}
