//! `tauri::generate_context!()` requires `frontendDist` (`../dist`) to exist at compile
//! time. Create it when missing so `cargo clippy/test --workspace` works on a fresh clone
//! without npm; the real UI comes from `npm run build`.

use std::path::Path;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-lib=dylib=c++_shared");
    }
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dist");
    if let Err(err) = std::fs::create_dir_all(&dist) {
        panic!("cannot create {}: {err}", dist.display());
    }
    tauri_build::build();
    // Tauri links its Windows resources (icon, manifest) into the app's exe only. The unit
    // tests of the library find the same file here (`test_manifest` in `src/lib.rs`).
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        if let Ok(out_dir) = std::env::var("OUT_DIR") {
            println!("cargo:rustc-link-search=native={out_dir}");
        }
    }
}
