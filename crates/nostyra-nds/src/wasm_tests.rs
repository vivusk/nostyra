//! A state of one platform goes on in the same way on another: the native build against
//! WebAssembly, in both directions.

use std::path::{Path, PathBuf};
use std::process::Command;

use nostyra_core_kit::SavedState;

use crate::console::Console;
use crate::state_tests::{hash, noisy_console, run, state, EFFECTS_ROM, LOAD_ROM};

const FRAMES: u32 = 10;

/// Runs every `<n>.state` in a folder for some frames and writes `<n>.wasm`: the state, then a
/// number for the sound.
const SCRIPT: &str = r#"
const fs = require('fs');
const [wasm, rom, folder, count, frames] = process.argv.slice(1);
const module = new WebAssembly.Module(fs.readFileSync(wasm));
const imports = {};
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
    (imports[from] ??= {})[name] = () => 0;
}
const { memory, buffer, start, load, run, save, saved, heard } =
    new WebAssembly.Instance(module, imports).exports;
const give = (bytes) => {
    // Making room can move the memory, so the view comes afterwards.
    const at = buffer(bytes.length);
    new Uint8Array(memory.buffer).set(bytes, at);
};
give(fs.readFileSync(rom));
if (!start()) throw new Error('the ROM was refused');
for (let n = 0; n < +count; n++) {
    give(fs.readFileSync(`${folder}/${n}.state`));
    if (!load()) throw new Error(`state ${n} was refused`);
    run(+frames, 1);
    const size = save();
    const sound = new BigUint64Array([heard()]);
    const state = new Uint8Array(memory.buffer, saved(), size);
    fs.writeFileSync(`${folder}/${n}.wasm`, Buffer.concat([state, new Uint8Array(sound.buffer)]));
}
"#;

/// Builds the harness, or says what this computer lacks for that.
fn build_harness(root: &Path) -> Result<PathBuf, String> {
    if let Err(error) = Command::new("node").arg("--version").output() {
        return Err(format!("Node.js: {error}"));
    }
    let target = root.join("target/wasm-check");
    let output = Command::new(env!("CARGO"))
        .args(["build", "--release", "-p", "nostyra-nds"])
        .args(["--example", "wasm_harness"])
        .args(["--target", "wasm32-unknown-unknown", "--target-dir"])
        .arg(&target)
        .current_dir(root)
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
    let heard = run(console, FRAMES, true);
    let mut end = state(console);
    end.extend(hash(heard.into_iter().flat_map(i16::to_le_bytes)).to_le_bytes());
    end
}

/// The state without the number for the sound.
fn state_of(end: &[u8]) -> &[u8] {
    &end[..end.len() - 8]
}

#[test]
fn states_go_on_the_same_natively_and_in_webassembly() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let harness = match build_harness(&root) {
        Ok(harness) => harness,
        Err(missing) => {
            // Set where it has to run.
            assert!(
                std::env::var_os("NDS_TEST_NEEDS_WASM").is_none(),
                "{missing}"
            );
            eprintln!("skipped, this computer lacks {missing}");
            return;
        }
    };
    let folder = std::env::temp_dir().join(format!("nostyra-nds-wasm-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let in_wasm = |states: &[&[u8]]| -> Vec<Vec<u8>> {
        for (n, state) in states.iter().enumerate() {
            std::fs::write(folder.join(format!("{n}.state")), state).unwrap();
        }
        let output = Command::new("node")
            .args(["-e", SCRIPT])
            .arg(&harness)
            .arg(root.join("test-assets/roms/nostyra-test-load.nds"))
            .arg(&folder)
            .args([states.len().to_string(), FRAMES.to_string()])
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{errors}");
        let read = |n| std::fs::read(folder.join(format!("{n}.wasm"))).unwrap();
        (0..states.len()).map(read).collect()
    };

    let mut console = Console::start(LOAD_ROM).unwrap();
    // The three scenes, then random programs.
    let mut first: Vec<_> = [100, 500, 600]
        .map(|frames| {
            run(&mut console, frames, false);
            state(&mut console)
        })
        .into();
    // The other program does not need its file any more: it lies in memory.
    let mut effects = Console::start(EFFECTS_ROM).unwrap();
    first.extend([100, 260, 1040].map(|frames| {
        run(&mut effects, frames, false);
        let mut saved = state(&mut effects);
        // The number of the game, behind the kit's header.
        let game = console.card.game.to_le_bytes();
        saved[16..24].copy_from_slice(&game);
        saved
    }));
    first.extend((0..8).map(|seed| {
        let mut console = noisy_console(seed);
        run(&mut console, 1, false);
        state(&mut console)
    }));
    let native: Vec<_> = first
        .iter()
        .map(|state| go_on(&mut console, state))
        .collect();
    let wasm = in_wasm(&first.iter().map(Vec::as_slice).collect::<Vec<_>>());
    // What one made, the other continues.
    let from_wasm: Vec<_> = wasm
        .iter()
        .map(|end| go_on(&mut console, state_of(end)))
        .collect();
    let from_native = in_wasm(&native.iter().map(|end| state_of(end)).collect::<Vec<_>>());
    std::fs::remove_dir_all(&folder).unwrap();
    for n in 0..first.len() {
        assert!(first[n] != state_of(&native[n]), "state {n} does nothing");
        assert!(native[n] == wasm[n], "state {n}");
        assert!(from_wasm[n] == from_native[n], "state {n}, going on");
    }
}
