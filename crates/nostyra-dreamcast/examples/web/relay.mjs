// A real game on three kinds of computers by turns: each frame another build goes on with the
// state that the one before has left. A fourth runs all frames itself, and every state has to
// be the same as its own, byte for byte.
//
//   cargo build --release -p nostyra-dreamcast --example relay
//   cargo build --release -p nostyra-dreamcast --example relay --target x86_64-apple-darwin \
//     --target-dir target/intel
//   RUSTFLAGS="-C target-feature=+simd128" cargo build --release -p nostyra-dreamcast --lib \
//     --target wasm32-unknown-unknown --target-dir target/web-cores
//   node crates/nostyra-dreamcast/examples/web/relay.mjs <game> <state> <frames> [buttons]
//
// Buttons are pressed for five frames of every forty, one after the other: `0,3,8` are A,
// start and B, as in libretro.
import { spawn } from "node:child_process";
import { closeSync, openSync, readdirSync, readFileSync, readSync, statSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../../../", import.meta.url));
const [game, stateFile, frames, buttonList = ""] = process.argv.slice(2);
const buttons = buttonList.split(",").filter(Boolean).map(Number);

function native(name, path) {
  const child = spawn(join(root, path), [game], { stdio: ["pipe", "pipe", "inherit"] });
  let parts = [];
  let size = 0;
  let wake = () => {};
  child.stdout.on("data", (part) => {
    parts.push(part);
    size += part.length;
    wake();
  });
  child.on("exit", (code) => {
    if (code) throw new Error(`${name} has ended with ${code}`);
  });
  const read = async (count) => {
    while (size < count) await new Promise((done) => (wake = done));
    const all = Buffer.concat(parts);
    parts = [all.subarray(count)];
    size = all.length - count;
    return all.subarray(0, count);
  };
  const order = (kind, number) => {
    const head = Buffer.alloc(5);
    head.write(kind, "latin1");
    head.writeUInt32LE(number, 1);
    child.stdin.write(head);
  };
  return {
    name,
    load: (state) => {
      order("L", state.length);
      child.stdin.write(state);
    },
    run: async (pad) => {
      order("R", pad);
      return read((await read(4)).readUInt32LE());
    },
    end: () => child.stdin.end(),
  };
}

function web() {
  const files = [];
  const path = "target/web-cores/wasm32-unknown-unknown/release/nostyra_dreamcast_libretro.wasm";
  const module = new WebAssembly.Module(readFileSync(join(root, path)));
  const imports = {
    page: {
      read_file: (number, offset, to, size) =>
        readSync(files[number], new Uint8Array(core.memory.buffer, to, size), 0, size, offset) === size,
    },
  };
  const core = new WebAssembly.Instance(module, imports).exports;
  const put = (bytes) => {
    const at = core.web_buffer(bytes.length);
    new Uint8Array(core.memory.buffer, at, bytes.length).set(bytes);
    return bytes.length;
  };
  const folder = dirname(game);
  for (const name of readdirSync(folder)) {
    const file = join(folder, name);
    if (!statSync(file).isFile()) continue;
    put(Buffer.from(name));
    core.web_add_file(files.length, statSync(file).size);
    files.push(openSync(file));
  }
  if (!core.web_start(put(Buffer.from(basename(game))))) throw new Error("the web build does not start");
  return {
    name: "web",
    load: (state) => {
      put(state);
      if (!core.web_load_state()) throw new Error("the web build does not load the state");
    },
    run: async (pad) => {
      core.web_set_pad(0, pad, 0, 0, 0, 0);
      core.web_run(true, true);
      const size = core.web_save_state();
      return Buffer.from(new Uint8Array(core.memory.buffer, core.web_answer(), size));
    },
    end: () => files.forEach(closeSync),
  };
}

const alone = native("alone", "target/release/examples/relay");
const team = [
  native("arm", "target/release/examples/relay"),
  native("intel", "target/intel/x86_64-apple-darwin/release/examples/relay"),
  web(),
];
let state = readFileSync(stateFile);
alone.load(state);
let changed = 0;
for (let frame = 0; frame < Number(frames); frame++) {
  const runner = team[frame % team.length];
  const isDown = buttons.length > 0 && frame % 40 < 5;
  const pad = isDown ? 1 << buttons[Math.floor(frame / 40) % buttons.length] : 0;
  runner.load(state);
  const [mine, expected] = await Promise.all([runner.run(pad), alone.run(pad)]);
  if (Buffer.compare(mine, expected) !== 0) {
    const at = mine.findIndex((byte, i) => byte !== expected[i]);
    throw new Error(`frame ${frame}, ${runner.name}: byte ${at} of the state is another one`);
  }
  changed += Number(Buffer.compare(mine, state) !== 0);
  state = mine;
}
console.log(`${basename(game)}: ${frames} frames by turns, ${changed} new states, all as alone`);
[alone, ...team].forEach((runner) => runner.end());
