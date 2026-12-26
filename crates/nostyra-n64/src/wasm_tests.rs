//! The native build and WebAssembly make the same states bit for bit, and each goes on with
//! those of the other.

use std::path::{Path, PathBuf};
use std::process::Command;

use nostyra_core_kit::SavedState;

use crate::console::Console;
use crate::fpu_check;
use crate::state_tests::{run, state, LOAD, SMALL};

const FRAMES: u32 = 40;

/// Prints the digest of the FPU. Then runs the program `rom` from its start, and from the
/// state `native`.
const SCRIPT: &str = r#"
const fs = require('fs');
const [wasm, folder, frames] = process.argv.slice(1);
// The harness reads no files; the core's functions for the page want one all the same.
const page = { read_file: () => 0 };
WebAssembly.instantiate(fs.readFileSync(wasm), { page }).then(({ instance }) => {
    const e = instance.exports;
    const put = (name) => {
        const file = fs.readFileSync(`${folder}/${name}`);
        const at = e.buffer(file.length);
        new Uint8Array(e.memory.buffer).set(file, at);
    };
    const save = (name) => {
        const size = e.save();
        fs.writeFileSync(`${folder}/${name}`, new Uint8Array(e.memory.buffer, e.buffer_address(), size));
    };
    console.log(BigInt.asUintN(64, e.fpu_digest()).toString());
    put('rom');
    if (!e.start()) throw new Error('the program does not start');
    e.run(+frames);
    save('wasm');
    put('native');
    if (!e.load()) throw new Error('the native state does not load');
    e.run(+frames);
    save('from_native');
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
        .args(["build", "--release", "-p", "nostyra-n64"])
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

#[test]
fn webassembly_and_the_native_build_agree_on_every_bit() {
    let harness = match build_harness() {
        Ok(harness) => harness,
        Err(missing) => {
            // Set where it has to run.
            assert!(
                std::env::var_os("N64_TEST_NEEDS_WASM").is_none(),
                "{missing}"
            );
            eprintln!("skipped, this computer lacks {missing}");
            return;
        }
    };
    for (n, rom) in [SMALL, LOAD].into_iter().enumerate() {
        let name = format!("nostyra-n64-wasm-{}-{n}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let mut console = Console::new(rom).unwrap();
        run(&mut console, FRAMES, true, true);
        let native = state(&mut console);
        std::fs::write(folder.join("rom"), rom).unwrap();
        std::fs::write(folder.join("native"), &native).unwrap();
        let output = Command::new("node")
            .args(["-e", SCRIPT])
            .arg(&harness)
            .arg(&folder)
            .arg(FRAMES.to_string())
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{errors}");
        let digest = String::from_utf8_lossy(&output.stdout);
        assert_eq!(digest.trim(), fpu_check::EXPECTED.to_string());

        let wasm = std::fs::read(folder.join("wasm")).unwrap();
        let from_native = std::fs::read(folder.join("from_native")).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(wasm == native, "program {n} from the start");
        assert!(console.load_state(&wasm));
        run(&mut console, FRAMES, true, true);
        assert!(state(&mut console) == from_native, "program {n}, going on");
    }
}
