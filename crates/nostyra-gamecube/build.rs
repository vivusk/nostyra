//! Says which machines the core translates programs for: `cfg(translates)`. iOS lets no app
//! write code, so the interpreter plays there. In a browser, translated code calls functions
//! of the core by their number, and gets a number there itself: the table of functions has to
//! be open for that.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(translates)");
    let of = |name: &str| std::env::var(name).unwrap_or_default();
    let machine = of("CARGO_CFG_TARGET_ARCH");
    let translates = match &machine[..] {
        "x86_64" | "wasm32" => true,
        "aarch64" => of("CARGO_CFG_TARGET_FAMILY") == "unix",
        _ => false,
    };
    if translates && of("CARGO_CFG_TARGET_OS") != "ios" {
        println!("cargo::rustc-cfg=translates");
    }
    if machine == "wasm32" {
        println!("cargo::rustc-link-arg=--export-table");
        println!("cargo::rustc-link-arg=--growable-table");
    }
}
