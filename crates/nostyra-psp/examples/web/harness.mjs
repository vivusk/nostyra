// Runs the core as WebAssembly in Node, on one thread as in a browser.
//
//   RUSTFLAGS="-C target-feature=+simd128" cargo build --release -p nostyra-psp \
//     --example wasm_harness --target wasm32-unknown-unknown --target-dir target/web-cores
//   node crates/nostyra-psp/examples/web/harness.mjs <command>
//
// check                       random programs, pictures, films and music end as on other computers
// film <stream>               a number for the pictures of a film, and the time for them
// measure <game> [option]...  milliseconds per frame, and a number for the state at the end:
//                             frames=120 passes=3 at=60,316 or state=<file>
import { closeSync, fstatSync, openSync, readFileSync, readSync } from "node:fs";

const root = new URL("../../../../", import.meta.url);
const module = new WebAssembly.Module(
  readFileSync(
    process.env.WASM ??
      new URL("target/web-cores/wasm32-unknown-unknown/release/examples/wasm_harness.wasm", root),
  ),
);
let game;
const host = {
  now: () => performance.now(),
  read(at, into, size) {
    const bytes = new Uint8Array(core.memory.buffer, into, size);
    return readSync(game, bytes, 0, size, at) === size;
  },
};
const imports = { host };
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  imports[from] ??= {};
  imports[from][name] ??= () => {
    throw new Error(`${from}.${name} is not there`);
  };
}
const { exports: core } = new WebAssembly.Instance(module, imports);
const hex = (number) => BigInt.asUintN(64, number).toString(16).padStart(16, "0");
const [command, name, ...options] = process.argv.slice(2);

function put(bytes) {
  const at = core.buffer(bytes.length);
  new Uint8Array(core.memory.buffer, at, bytes.length).set(bytes);
}

function save() {
  const size = core.save();
  return new Uint8Array(core.memory.buffer, core.saved(), size).slice();
}

function load(state) {
  put(state);
  if (!core.load()) throw new Error("the state does not fit");
}

function check() {
  const list = new URL("crates/nostyra-psp/tests/random/results.txt", root);
  const expected = readFileSync(list, "utf8").split("\n").filter(Boolean);
  const wrong = expected.filter((result, seed) => hex(core.random_result(seed)) !== result);
  const right = expected.length - wrong.length;
  console.log(`${right} of ${expected.length} random programs and pictures end alike`);
  const films = core.right_films();
  console.log(`${films} of 3 films end alike`);
  const music = core.right_music();
  console.log(`${music} of 2 pieces of music end alike`);
  if (wrong.length > 0 || films !== 3 || music !== 2) process.exitCode = 1;
}

function film() {
  put(readFileSync(name));
  const start = performance.now();
  const sum = core.film();
  console.log(`${hex(sum)} ${(performance.now() - start).toFixed(0)} ms`);
}

function measure() {
  const settings = { frames: 120, passes: 3, at: "60,316,572,828" };
  for (const option of options) {
    const [key, value] = option.split("=");
    settings[key] = value;
  }
  game = openSync(name);
  put(new TextEncoder().encode(name));
  if (!core.start(fstatSync(game).size)) throw new Error("the game does not start");
  let frame = 0;
  const places = settings.state
    ? [[settings.state.split("/").pop(), () => readFileSync(settings.state)]]
    : settings.at.split(",").map((at) => [
        `frame ${at}`,
        () => {
          core.run(at - frame, true);
          frame = Number(at);
          return save();
        },
      ]);
  for (const [title, place] of places) {
    const state = place();
    const passes = [];
    const times = [];
    let end;
    for (let pass = 0; pass < settings.passes; pass++) {
      load(state);
      core.run(6, true);
      core.forget();
      let all = 0;
      for (let i = 0; i < settings.frames; i++) {
        const begin = performance.now();
        core.run(1, true);
        const time = performance.now() - begin;
        all += time;
        times.push(time);
      }
      const units = [0, 1, 2, 3].map((unit) => core.cost(unit) / settings.frames);
      passes.push([all / settings.frames, ...units]);
      core.save();
      end = hex(core.saved_hash());
    }
    load(state);
    passes.sort((a, b) => a[0] - b[0]);
    times.sort((a, b) => a - b);
    const [all, lists, vertices, dots, show] = passes[passes.length >> 1];
    const text = (number) => number.toFixed(2).padStart(6);
    console.log(
      title.padEnd(12) + `${text(all)} ms  p99 ${text(times[Math.floor(times.length * 0.99)])}` +
        ` | cpu ${text(all - lists - vertices - dots - show)} lists ${text(lists)}` +
        ` vertices ${text(vertices)} dots ${text(dots)} show ${text(show)}` +
        ` | memory ${core.memory.buffer.byteLength >> 20} MB, ends as ${end}`,
    );
  }
  closeSync(game);
}

if (command === "check") {
  check();
} else if (command === "film") {
  film();
} else if (command === "measure") {
  measure();
} else {
  console.log("usage: node harness.mjs check | measure <game> [option]...");
}
