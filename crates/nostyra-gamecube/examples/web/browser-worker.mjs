// The worker of `browser.mjs`.
import * as glue from "/core.js";
import { translatedCode } from "/jit.mjs";

const post = (path, body) => fetch(path, { method: "POST", body });
const say = (text) => post("/say", text);
for (const kind of ["error", "warn"]) {
  const before = console[kind];
  console[kind] = (...all) => {
    before(...all);
    void say(`${kind}: ${all.join(" ")}`.slice(0, 2000));
  };
}

async function run() {
  const settings = await (await fetch("/settings")).json();
  const page = {
    read_file(_, offset, to, size) {
      const request = new XMLHttpRequest();
      request.open("GET", "/game", false);
      request.responseType = "arraybuffer";
      request.setRequestHeader("Range", `bytes=${offset}-${offset + size - 1}`);
      request.send();
      new Uint8Array(core.memory.buffer, to, size).set(new Uint8Array(request.response));
      return 1;
    },
  };
  const imports = { "./nostyra_gamecube_libretro_bg.js": glue, jit: translatedCode(() => core), page };
  const { instance } = await WebAssembly.instantiateStreaming(fetch("/core.wasm"), imports);
  const core = instance.exports;
  glue.__wbg_set_wasm(core);
  core.__wbindgen_start?.();
  const put = (bytes) => {
    const at = core.web_buffer(bytes.length);
    new Uint8Array(core.memory.buffer, at, bytes.length).set(bytes);
  };
  const take = (length) => new Uint8Array(core.memory.buffer, core.web_answer(), length).slice();

  const canvas = new OffscreenCanvas(640, 480);
  await glue.web_prepare(canvas, Number(settings.scale ?? 1));
  const name = new TextEncoder().encode(settings.name);
  put(name);
  core.web_add_file(0, settings.size);
  put(name);
  if (!core.web_start(name.length)) throw new Error(new TextDecoder().decode(take(core.web_take_message())));
  if (settings.state) {
    put(new Uint8Array(await (await fetch("/state")).arrayBuffer()));
    if (!core.web_load_state()) throw new Error("the state does not fit");
  }
  const presses = (settings.press ?? "").split(",").filter(Boolean).map((press) => press.split(":"));
  let field = 0;
  for (let pass = 0; pass < Number(settings.passes); pass++) {
    const times = [];
    for (let i = 0; i < Number(settings.fields); i++, field++) {
      const held = presses.filter(([at]) => field >= at && field < Number(at) + 5);
      core.web_set_pad(0, held.reduce((all, [, bits]) => all | parseInt(bits, 16), 0), 0, 0, 0, 0);
      const start = performance.now();
      core.web_run(1, 1);
      times.push(performance.now() - start);
      // The browser needs a moment for what was drawn, as between two pictures of a screen.
      await new Promise((done) => requestAnimationFrame(done));
    }
    const sorted = times.toSorted((a, b) => a - b);
    const mean = times.reduce((sum, time) => sum + time, 0) / times.length;
    const p99 = sorted[Math.floor(times.length * 0.99)];
    await say(`${mean.toFixed(2)} ms a field, p99 ${p99.toFixed(1)}, worst ${sorted.at(-1).toFixed(1)}`);
  }
  await say(`picture: ${canvas.width} x ${canvas.height}`);
  if (settings.shot) {
    core.web_run(1, 1);
    const copy = new OffscreenCanvas(canvas.width, canvas.height);
    copy.getContext("2d").drawImage(canvas, 0, 0);
    await post("/shot", await copy.convertToBlob({ type: "image/png" }));
  }
  if (settings.save) {
    let size = core.web_save_state();
    if (size === 0) {
      await glue.web_state_ready();
      size = core.web_save_state();
    }
    await post("/save", take(size));
  }
}

run().then(() => post("/end"), (error) => post("/end", String(error.stack ?? error)));
