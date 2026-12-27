//! What tests of translated code share.

use nostyra_gamecube_libretro::jit::Jit;
use nostyra_gamecube_libretro::model::Model;

/// What the tests say where there is no translated code.
#[allow(dead_code)]
pub const NOTHING_COMPARED: &str = "no translated code on this machine: NOTHING IS COMPARED. \
    Under Apple's Rosetta set ROSETTA_ADVERTISE_AVX=1.";

/// A translator that translates every block at once, or nothing where there is none.
pub fn translator() -> Option<Box<Jit>> {
    translator_of(Model::GameCube)
}

#[allow(dead_code)]
pub fn translator_of(model: Model) -> Option<Box<Jit>> {
    #[cfg(target_arch = "wasm32")]
    say_what_failed();
    #[cfg_attr(not(target_arch = "wasm32"), expect(unused_mut))]
    let mut jit = Box::new(Jit::of(model)?);
    #[cfg(target_arch = "wasm32")]
    {
        jit.patience = 0;
    }
    Some(jit)
}

/// WebAssembly alone has no way to print.
#[cfg(target_arch = "wasm32")]
fn say_what_failed() {
    #[link(wasm_import_module = "test")]
    unsafe extern "C" {
        fn say(text: *const u8, bytes: usize);
    }
    std::panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        // SAFETY: the host only reads the text.
        unsafe { say(text.as_ptr(), text.len()) };
    }));
}
