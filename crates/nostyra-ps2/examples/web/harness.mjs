// Runs the core as WebAssembly in Node, on one thread as in a browser and without drawing.
//
//   RUSTFLAGS="-C target-feature=+simd128" cargo build --release -p nostyra-ps2 \
//     --example wasm_harness --target wasm32-unknown-unknown --target-dir target/web-cores
//   node crates/nostyra-ps2/examples/web/harness.mjs <game> [option]...
//
// Milliseconds per field, the memory, and a number for the state at the end:
//   with=<folder> that the example `states` wrote on another machine: goes on from there
//   and compares; card=<file>, press=field:buttons,..., fields=400, jit=0 for the
//   interpreter alone, end=<file> to keep the last state
import { fstatSync, openSync, readFileSync, readSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { translatedCode } from "../../../../apps/launcher/src/player/translated-code.ts";

const root = new URL("../../../../", import.meta.url);
const built = "target/web-cores/wasm32-unknown-unknown/release/examples/wasm_harness.wasm";
const module = new WebAssembly.Module(readFileSync(process.env.WASM ?? new URL(built, root)));
const [name, ...options] = process.argv.slice(2);
const settings = { fields: 400, jit: 1, press: "" };
for (const option of options) {
  const at = option.indexOf("=");
  settings[option.slice(0, at)] = option.slice(at + 1);
}
const game = openSync(name);
const host = {
  read(at, into, size) {
    const bytes = new Uint8Array(core.memory.buffer, into, size);
    const got = readSync(game, bytes, 0, size, at);
    if (got !== size) console.error(`${got} of ${size} bytes read at ${at}`);
    return got === size;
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
const taken = (size) => Buffer.from(core.memory.buffer.slice(core.saved(), core.saved() + size));
const same = (file, size) => readFileSync(`${settings.with}/${file}`).equals(taken(size));

put(new TextEncoder().encode(name));
if (!core.start(fstatSync(game).size)) throw new Error("the game does not start");
if (settings.card) {
  put(readFileSync(settings.card));
  core.card();
}
core.translate(Number(settings.jit) !== 0);
if (settings.with) {
  put(readFileSync(`${settings.with}/at.state`));
  if (!core.load()) throw new Error("the state was refused");
  console.log(`saved again at once, the same: ${same("at.state", core.save())}`);
}
const presses = settings.press
  .split(/[\s,]+/)
  .filter(Boolean)
  .map((press) => press.split(":"))
  .map(([field, buttons]) => [Number(field), parseInt(buttons, 16)]);
const times = [];
for (let i = 0; i < Number(settings.fields); i++) {
  const next = core.fields() + 1;
  const press = presses.findLast(([field]) => field <= next);
  const start = performance.now();
  core.run(press?.[1] ?? 0);
  times.push(performance.now() - start);
}
// Halves: in the first one much is still translated.
const half = times.length >> 1;
for (const part of [times.slice(0, half), times.slice(half)].filter((part) => part.length)) {
  const sorted = part.toSorted((a, b) => a - b);
  const mean = part.reduce((sum, time) => sum + time, 0) / part.length;
  const p99 = sorted[Math.floor(part.length * 0.99)];
  const worst = sorted.at(-1);
  console.log(`${mean.toFixed(2)} ms a field, p99 ${p99.toFixed(1)}, worst ${worst.toFixed(1)}`);
}
const work = (from) => [0, 1, 2, 3, 4].map((i) => core.work(from + i)).join(", ");
console.log(`blocks, instructions, bytes, dropped, cleared: ${work(0)}; units ${work(5)}`);
console.log(`memory ${(core.memory.buffer.byteLength / 2 ** 20).toFixed(0)} MB`);
if (settings.with) {
  console.log(`the sound, the same: ${same("sound", core.sound())}`);
}
const size = core.save();
if (settings.with) console.log(`the end, the same: ${same("end.state", size)}`);
if (settings.end) writeFileSync(settings.end, taken(size));
const digest = createHash("sha256").update(taken(size)).digest("hex").slice(0, 16);
console.log(`${size} bytes, ${digest}`);
