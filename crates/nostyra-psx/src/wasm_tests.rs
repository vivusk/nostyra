//! A state of one platform goes on in the same way on another: the native build against
//! WebAssembly, in both directions.

use std::path::{Path, PathBuf};
use std::process::Command;

use nostyra_core_kit::SavedState;

use crate::console::Console;
use crate::test_programs::{console_with_discs, noisy_console, state, stir, Random};

const FRAMES: u32 = 12;
const SEEDS: u64 = 12;

/// Runs every `<n>.state` in a folder for some frames and writes `<n>.wasm`.
const SCRIPT: &str = r#"
const fs = require('fs');
const [wasm, folder, count, frames] = process.argv.slice(1);
// The harness reads no files; the core's functions for the page want one all the same.
const page = { read_file: () => 0 };
WebAssembly.instantiate(fs.readFileSync(wasm), { page }).then(({ instance }) => {
    const { memory, buffer, go_on } = instance.exports;
    for (let n = 0; n < +count; n++) {
        const state = fs.readFileSync(`${folder}/${n}.state`);
        const at = buffer(state.length);
        new Uint8Array(memory.buffer).set(state, at);
        const size = go_on(+frames);
        fs.writeFileSync(`${folder}/${n}.wasm`, new Uint8Array(memory.buffer, at, size));
    }
}).catch((error) => { console.error(error); process.exit(1); });
"#;

/// Builds the harness, or says what this computer lacks for that.
fn build_harness() -> Result<PathBuf, String> {
    if let Err(error) = Command::new("node").arg("--version").output() {
        return Err(format!("Node.js: {error}"));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = root.join("target/wasm-check");
    let output = Command::new(env!("CARGO"))
        .args(["build", "--release", "-p", "nostyra-psx"])
        .args(["--example", "wasm_harness"])
        .args(["--target", "wasm32-unknown-unknown", "--target-dir"])
        .arg(&target)
        .current_dir(&root)
        .output()
        .map_err(|error| format!("cargo: {error}"))?;
    let errors = String::from_utf8_lossy(&output.stderr);
    if errors.contains("target may not be installed") {
        return Err("the target wasm32-unknown-unknown".into());
    }
    assert!(output.status.success(), "{errors}");
    Ok(target.join("wasm32-unknown-unknown/release/examples/wasm_harness.wasm"))
}

fn go_on(console: &mut Console, saved: &[u8]) -> Vec<u8> {
    assert!(console.load_state(saved));
    for _ in 0..FRAMES {
        console.run_frame();
    }
    state(console)
}

#[test]
fn states_go_on_the_same_natively_and_in_webassembly() {
    let harness = match build_harness() {
        Ok(harness) => harness,
        Err(missing) => {
            // Set where it has to run.
            assert!(
                std::env::var_os("PSX_TEST_NEEDS_WASM").is_none(),
                "{missing}"
            );
            eprintln!("skipped, this computer lacks {missing}");
            return;
        }
    };
    let folder = std::env::temp_dir().join(format!("nostyra-psx-wasm-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let in_wasm = |states: &[Vec<u8>]| -> Vec<Vec<u8>> {
        for (n, state) in states.iter().enumerate() {
            std::fs::write(folder.join(format!("{n}.state")), state).unwrap();
        }
        let output = Command::new("node")
            .args(["-e", SCRIPT])
            .arg(&harness)
            .arg(&folder)
            .args([states.len().to_string(), FRAMES.to_string()])
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{errors}");
        let read = |n| std::fs::read(folder.join(format!("{n}.wasm"))).unwrap();
        (0..states.len()).map(read).collect()
    };

    let first: Vec<_> = (0..SEEDS)
        .map(|seed| {
            let mut console = noisy_console(seed);
            console.run_frame();
            stir(&mut console, &mut Random(seed));
            state(&mut console)
        })
        .collect();
    let mut console = console_with_discs(false);
    let native: Vec<_> = first
        .iter()
        .map(|state| go_on(&mut console, state))
        .collect();
    let wasm = in_wasm(&first);
    // What one made, the other continues.
    let from_wasm: Vec<_> = wasm
        .iter()
        .map(|state| go_on(&mut console, state))
        .collect();
    let from_native = in_wasm(&native);
    std::fs::remove_dir_all(&folder).unwrap();
    for seed in 0..SEEDS as usize {
        assert!(first[seed] != native[seed], "seed {seed} does nothing");
        assert!(native[seed] == wasm[seed], "seed {seed}");
        assert!(
            from_wasm[seed] == from_native[seed],
            "seed {seed}, going on"
        );
    }
}
