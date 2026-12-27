// The worker of `browser.mjs`.
import * as glue from "/core.js";
import { CoreModule } from "/core-module.ts";
import { PicturePainter } from "/picture-painter.ts";

const post = (path, body) => fetch(path, { method: "POST", body });
const say = (text) => post("/say", text);
for (const kind of ["error", "warn"]) {
  const before = console[kind];
  console[kind] = (...all) => {
    before(...all);
    void say(`${kind}: ${all.join(" ")}`.slice(0, 2000));
  };
}

function readGame(_, offset, size) {
  const request = new XMLHttpRequest();
  request.open("GET", "/game", false);
  request.responseType = "arraybuffer";
  request.setRequestHeader("Range", `bytes=${offset}-${offset + size - 1}`);
  request.send();
  return new Uint8Array(request.response);
}

const BUTTONS = "B Y SELECT START UP DOWN LEFT RIGHT A X L R L2 R2 L3 R3".split(" ");
const toStick = (text) => Math.trunc(Number(text) * 32767);

/** What a script holds in a field, see `examples/shared/script.rs`. */
function scripted(script, field) {
  const input = { buttons: 0, sticks: [0, 0, 0, 0], pointer: null };
  for (const line of script.split(";")) {
    const [fields, ...words] = line.trim().split(/\s+/);
    const [from, to = from] = fields.split("-").map(Number);
    if (!(field >= from && field <= to)) continue;
    for (const word of words) {
      const [name, value] = word.split("=");
      if (BUTTONS.includes(name)) input.buttons |= 1 << BUTTONS.indexOf(name);
      const axis = ["LX", "LY", "RX", "RY"].indexOf(name);
      if (axis >= 0) input.sticks[axis] = toStick(value);
      if (name === "P") input.pointer = value.split(",").map(toStick);
    }
  }
  return input;
}

async function run() {
  const settings = await (await fetch("/settings")).json();
  const core = await CoreModule.create(await WebAssembly.compileStreaming(fetch("/core.wasm")), readGame, glue);
  await core.prepareDrawing();
  core.addFile(0, settings.name, settings.size);
  core.start(settings.name, new Uint8Array());
  if (settings.kept) {
    const bytes = new Uint8Array(await (await fetch("/kept")).arrayBuffer());
    if (bytes.length) core.writeFiles([{ path: "wii-saves.bin", time: 1, bytes }]);
  }
  const megabytes = () => `${(core.core.memory.buffer.byteLength / 2 ** 20).toFixed(0)} MB`;
  await say(`${megabytes()} after the start`);
  const loaded = settings.state && new Uint8Array(await (await fetch("/state")).arrayBuffer());
  if (loaded && !core.loadState(loaded)) throw new Error("the state does not fit");
  if (settings.card) {
    const card = new Uint8Array(await (await fetch("/card")).arrayBuffer());
    if (!core.writeMemory("saveFile", card)) throw new Error("the card does not fit");
  }
  const painter = new PicturePainter(new OffscreenCanvas(1, 1));
  const presses = (settings.press ?? "").split(",").filter(Boolean).map((press) => press.split(":"));
  let field = 0;
  let pictures = 0;
  const sound = [];
  for (let pass = 0; pass < Number(settings.passes); pass++) {
    const times = [];
    for (let i = 0; i < Number(settings.fields); i++, field++) {
      const held = presses.filter(([at]) => field >= at && field < Number(at) + 5);
      const buttons = held.reduce((all, [, bits]) => all | parseInt(bits, 16), 0);
      const start = performance.now();
      const now = settings.script ? scripted(settings.script, field + 1) : null;
      core.setPad(0, now ?? { buttons, sticks: [0, 0, 0, 0] });
      if (now) core.setPointer(now.pointer);
      core.run(true, true);
      const ran = performance.now() - start;
      const picture = core.picture();
      if (picture) painter.paint(picture);
      const time = performance.now() - start;
      times.push(time);
      if (time >= Number(settings.slow ?? Infinity)) {
        await say(`field ${field + 1}: ${time.toFixed(1)} ms, running ${ran.toFixed(1)}`);
      }
      pictures += picture ? 1 : 0;
      if (settings.sound) sound.push(core.samples());
      // The browser needs a moment for what was drawn, as between two pictures of a screen.
      const drawn = performance.now();
      await new Promise((done) => requestAnimationFrame(done));
      const wait = performance.now() - drawn;
      if (wait >= Number(settings.slow ?? Infinity)) {
        await say(`field ${field + 1}: the browser took ${wait.toFixed(1)} ms`);
      }
    }
    const sorted = times.toSorted((a, b) => a - b);
    const mean = times.reduce((sum, time) => sum + time, 0) / times.length;
    const p99 = sorted[Math.floor(times.length * 0.99)];
    await say(`${mean.toFixed(2)} ms a field, p99 ${p99.toFixed(1)}, worst ${sorted.at(-1).toFixed(1)}`);
  }
  await say(`${pictures} pictures, ${megabytes()}`);
  if (settings.sound) await post("/sound", new Blob(sound));
  if (settings.kept) await post("/kept", core.readFiles()[0]?.bytes ?? new Uint8Array());
  for (let message; (message = core.takeMessage()); ) await say(message);
  if (settings.card) await post("/card", core.readMemory("saveFile"));
  const start = performance.now();
  const state = settings.save && core.saveState();
  if (settings.shot) await post("/shot", await painter.screenshot());
  if (state) {
    const bytes = await state;
    if (!bytes) throw new Error("no state");
    await say(`a state of ${bytes.length} bytes after ${(performance.now() - start).toFixed(0)} ms`);
    await post("/save", bytes);
    if (!core.loadState(bytes)) throw new Error("its own state does not fit");
    await say(`${megabytes()} with states`);
  }
}

run().then(() => post("/end"), (error) => post("/end", String(error.stack ?? error)));
