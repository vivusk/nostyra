// Runs the core as WebAssembly in Node, on one thread as in a browser and without drawing.
//
//   RUSTFLAGS="-C target-feature=+simd128" cargo build --release -p nostyra-gamecube \
//     --example wasm_harness --target wasm32-unknown-unknown --target-dir target/web-cores
//   node crates/nostyra-gamecube/examples/web/harness.mjs <game> [option]...
//
// Milliseconds per field, and a number for the state at the end:
//   state=<file> from `states`, fields=60, passes=3, end=<file> to keep the last state,
//   jit=0 for the interpreter alone
import { fstatSync, openSync, readFileSync, readSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { translatedCode } from "../../../../apps/launcher/src/player/translated-code.ts";

const root = new URL("../../../../", import.meta.url);
const built = "target/web-cores/wasm32-unknown-unknown/release/examples/wasm_harness.wasm";
const module = new WebAssembly.Module(readFileSync(process.env.WASM ?? new URL(built, root)));
const [name, ...options] = process.argv.slice(2);
const settings = { fields: 60, passes: 3, jit: 1 };
for (const option of options) {
  const at = option.indexOf("=");
  settings[option.slice(0, at)] = option.slice(at + 1);
}
const game = openSync(name);
const host = {
  read(at, into, size) {
    const bytes = new Uint8Array(core.memory.buffer, into, size);
    return readSync(game, bytes, 0, size, at) === size;
  },
};
const imports = { host, jit: translatedCode(() => core) };
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  imports[from] ??= {};
  imports[from][name] ??= () => {
    throw new Error(`${from}.${name} is not there`);
  };
}
const { exports: core } = new WebAssembly.Instance(module, imports);

function put(bytes) {
  const at = core.buffer(bytes.length);
  new Uint8Array(core.memory.buffer, at, bytes.length).set(bytes);
}

put(new TextEncoder().encode(name));
if (!core.start(fstatSync(game).size)) throw new Error("the game does not start");
core.translate(Number(settings.jit) !== 0);
if (settings.state) {
  put(readFileSync(settings.state));
  if (!core.load()) throw new Error("the state does not fit");
}
const fields = Number(settings.fields);
for (let pass = 0; pass < Number(settings.passes); pass++) {
  const times = [];
  for (let field = 0; field < fields; field++) {
    const start = performance.now();
    core.run(1);
    times.push(performance.now() - start);
  }
  const sorted = times.toSorted((a, b) => a - b);
  const mean = times.reduce((sum, time) => sum + time, 0) / fields;
  const p99 = sorted[Math.floor(fields * 0.99)];
  console.log(`${mean.toFixed(2)} ms a field, p99 ${p99.toFixed(1)}, worst ${sorted.at(-1).toFixed(1)}`);
}
console.log(`blocks, instructions, bytes, thrown away: ${[0, 1, 2, 3].map(core.work).join(", ")}`);
const size = core.save();
const state = new Uint8Array(core.memory.buffer, core.saved(), size);
console.log(`${size} bytes, ${createHash("sha256").update(state).digest("hex").slice(0, 16)}`);
if (settings.end) writeFileSync(settings.end, state);
