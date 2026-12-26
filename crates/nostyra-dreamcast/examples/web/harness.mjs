// Runs the core as WebAssembly in Node, on one thread as in a browser.
//
//   RUSTFLAGS="-C target-feature=+simd128" cargo build --release -p nostyra-dreamcast \
//     --example wasm_harness --target wasm32-unknown-unknown --target-dir target/web-cores
//   node crates/nostyra-dreamcast/examples/web/harness.mjs <command>
//
// check                      random programs end as on other computers
// hash <elf> <frames>        a number for the state, as `play ... hash` gives it
// measure <elf> [option]...  milliseconds per frame: frames=120 passes=3 at=60,316 pace
import { readFileSync } from "node:fs";

const root = new URL("../../../../", import.meta.url);
const file = process.env.WASM ??
  new URL("target/web-cores/wasm32-unknown-unknown/release/examples/wasm_harness.wasm", root);
const module = new WebAssembly.Module(readFileSync(file));
// Programs without a disc need nothing else of the page.
const imports = { clock: { now: () => performance.now() } };
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  imports[from] ??= {};
  imports[from][name] ??= () => {
    throw new Error(`${from}.${name} is not there`);
  };
}
const { exports: core } = new WebAssembly.Instance(module, imports);
const hex = (number) => BigInt.asUintN(64, number).toString(16).padStart(16, "0");
const [command, name, ...options] = process.argv.slice(2);

function start(path, measures) {
  const bytes = readFileSync(path);
  const at = core.buffer(bytes.length);
  new Uint8Array(core.memory.buffer, at, bytes.length).set(bytes);
  if (!core.start(measures)) throw new Error("the program does not start");
}

function check() {
  const list = new URL("crates/nostyra-dreamcast/tests/random/results.txt", root);
  const expected = readFileSync(list, "utf8").split("\n").filter(Boolean);
  const wrong = expected.filter((result, seed) => hex(core.random_result(seed)) !== result);
  console.log(`${expected.length - wrong.length} of ${expected.length} random programs and pictures end alike`);
  if (wrong.length > 0) process.exitCode = 1;
}

const wait = (time) => new Promise((done) => setTimeout(done, time));

async function measure() {
  const settings = { frames: 120, passes: 3, at: "60,316,572,828" };
  for (const option of options) {
    const [key, value] = option.split("=");
    settings[key] = value ?? true;
  }
  start(name, true);
  let frame = 0;
  for (const at of settings.at.split(",").map(Number)) {
    core.run(at - frame, false);
    core.save();
    const passes = [];
    const times = [];
    for (let pass = 0; pass < settings.passes; pass++) {
      core.load();
      core.run(6, true);
      for (let unit = 0; unit < 4; unit++) core.cost(unit);
      let all = 0;
      let next = performance.now();
      for (let i = 0; i < settings.frames; i++) {
        const begin = performance.now();
        core.run(1, true);
        const time = performance.now() - begin;
        all += time;
        times.push(time);
        if (settings.pace) {
          next += 1000 / 59.94;
          await wait(Math.max(0, next - performance.now()));
        }
      }
      const units = [0, 1, 2, 3].map((unit) => core.cost(unit) / settings.frames);
      passes.push([all / settings.frames, ...units]);
    }
    core.load();
    frame = at;
    passes.sort((a, b) => a[0] - b[0]);
    times.sort((a, b) => a - b);
    const [all, tiles, prepare, draw, show] = passes[passes.length >> 1];
    const text = (number) => number.toFixed(2).padStart(6);
    console.log(
      `frame ${at}`.padEnd(12) + `${text(all)} ms ${(1000 / all).toFixed(0).padStart(4)} fps` +
        `  p99 ${text(times[Math.floor(times.length * 0.99)])}` +
        ` | cpu ${text(all - tiles - prepare - draw - show)} tiles ${text(tiles)}` +
        ` prepare ${text(prepare)} draw ${text(draw)} show ${text(show)}`,
    );
  }
}

if (command === "check") {
  check();
} else if (command === "hash") {
  start(name, false);
  core.run(Number(options[0]), true);
  core.save();
  console.log(hex(core.saved_hash()));
} else if (command === "measure") {
  await measure();
} else {
  console.log("usage: node harness.mjs check | hash <elf> <frames> | measure <elf> [option]...");
}
