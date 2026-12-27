// Runs tests that were built for WebAssembly:
//   RUSTFLAGS="-C target-feature=+simd128" \
//     CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/crates/nostyra-gamecube/examples/web/run-tests.mjs" \
//     cargo test --release -p nostyra-gamecube --test translated --test special_values \
//     --target wasm32-unknown-unknown --target-dir target/web-cores
import { readFileSync } from "node:fs";
import { translatedCode } from "../../../../apps/launcher/src/player/translated-code.ts";

const module = new WebAssembly.Module(readFileSync(process.argv[2]));
const imports = {
  jit: translatedCode(() => core),
  test: {
    say(at, size) {
      console.log(new TextDecoder().decode(new Uint8Array(core.memory.buffer, at, size)));
    },
  },
};
// Parts of the drawing library that no test calls.
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  imports[from] ??= {};
  imports[from][name] ??= () => {
    throw new Error(`${from}.${name} is not there`);
  };
}
const { exports: core } = new WebAssembly.Instance(module, imports);
const start = performance.now();
if (core.main(0, 0) !== 0) process.exit(1);
console.log(`passed in ${((performance.now() - start) / 1000).toFixed(1)} s`);
