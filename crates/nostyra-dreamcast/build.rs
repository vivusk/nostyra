//! Says which machines the core translates programs for: `cfg(translates)`. iOS lets no app
//! write code, so the interpreter plays there. It does in browsers, too: most of a picture's
//! time is drawing there, and new modules cost more than translated code saves.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(translates)");
    let machine = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let is_translated = match &machine[..] {
        // Nobody has tried it on Windows for ARM.
        "aarch64" => system != "ios" && system != "windows",
        "x86_64" => system != "ios",
        _ => false,
    };
    if is_translated {
        println!("cargo::rustc-cfg=translates");
    }
}
