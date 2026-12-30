//! Says which machines the core translates programs for: `cfg(translates)`. iOS lets no app
//! write code, so the interpreter plays there. In a browser, translated code calls functions
//! of the core by their number, and gets a number there itself: the table of functions has to
//! be open for that.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(translates)");
    let machine = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let system = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if matches!(&machine[..], "aarch64" | "x86_64" | "wasm32") && system != "ios" {
        println!("cargo::rustc-cfg=translates");
    }
    // Whether the processor surely multiplies and adds in one step: see `float/single.rs`.
    println!("cargo::rustc-check-cfg=cfg(fused)");
    if machine == "aarch64" {
        println!("cargo::rustc-cfg=fused");
    }
    if machine == "wasm32" {
        println!("cargo::rustc-link-arg=--export-table");
        println!("cargo::rustc-link-arg=--growable-table");
    }
}
