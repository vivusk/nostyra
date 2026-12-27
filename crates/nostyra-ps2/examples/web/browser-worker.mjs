// The worker of `browser.mjs`.
import * as glue from "/core.js";
import { CoreModule } from "/core-module.ts";
import { FramePacer } from "/frame-pacer.ts";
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

/** The pad's bits for the buttons of libretro, as in `libretro_core.rs`. */
const PAD_BITS = [
  0x4000, 0x8000, 0x0001, 0x0008, 0x0010, 0x0040, 0x0080, 0x0020, 0x2000, 0x1000, 0x0400, 0x0800, 0x0100, 0x0200,
  0x0002, 0x0004,
];
const libretro = (bits) => PAD_BITS.reduce((all, bit, i) => (bits & bit ? all | (1 << i) : all), 0);

async function run() {
  const settings = await (await fetch("/settings")).json();
  const core = await CoreModule.create(await WebAssembly.compileStreaming(fetch("/core.wasm")), readGame, glue);
  await core.prepareDrawing();
  core.addFile(0, settings.name, settings.size);
  core.start(settings.name, new Uint8Array());
  if (settings.card) {
    const card = new Uint8Array(await (await fetch("/card")).arrayBuffer());
    if (!core.writeMemory("saveFile", card)) throw new Error("the card does not fit");
  }
  if (settings.state) {
    const state = new Uint8Array(await (await fetch("/state")).arrayBuffer());
    const start = performance.now();
    if (!core.loadState(state)) throw new Error("the state does not fit");
    await say(`loaded in ${(performance.now() - start).toFixed(0)} ms`);
  }
  const painter = new PicturePainter(new OffscreenCanvas(1, 1));
  const presses = (settings.press ?? "")
    .split(",")
    .filter(Boolean)
    .map((press) => press.split(":"));
  const sound = [];
  const heap = () => (core.core.memory.buffer.byteLength / 2 ** 20).toFixed(0);
  const refresh = () => new Promise((done) => requestAnimationFrame(done));
  let field = Number(settings.from ?? 0);
  let pictures = 0;
  /** Runs that ended early because the game waits for the graphics card. */
  let waits = 0;
  let samples = 0;
  const runField = (video) => {
    const press = presses.findLast(([at]) => Number(at) <= field + 1);
    const start = performance.now();
    core.setPad(0, { buttons: libretro(parseInt(press?.[1] ?? "0", 16)), sticks: [0, 0, 0, 0] });
    core.run(video, true);
    const heard = core.samples();
    samples += heard.length / 2;
    if (settings.sound) sound.push(heard);
    const picture = core.picture();
    if (picture) {
      painter.paint(picture);
      pictures++;
      field++;
    } else waits++;
    return performance.now() - start;
  };

  /** Runs fields whenever the page's own clock wants them, and follows the queue of sound. */
  const inRealTime = async (count) => {
    const pacer = new FramePacer();
    const [begun, first, before] = [performance.now(), samples, pictures];
    const times = [];
    let [silences, silent, playing, played, last] = [0, 0, false, samples, begun];
    while (times.length < count) {
      const now = await refresh();
      for (let due = pacer.framesDue(now, core.fps); due > 0; due--) times.push(runField(due === 1));
      const end = performance.now();
      const wanted = ((end - last) * core.sampleRate) / 1000;
      last = end;
      if (playing) played += wanted;
      // What just came was not there yet when the loudspeaker wanted it.
      const missing = played - samples;
      if (playing && missing > 0) {
        [silences, silent, playing] = [silences + 1, silent + missing / core.sampleRate, false];
        played = samples;
      }
      if (samples - played >= 0.06 * core.sampleRate) playing = true;
    }
    const seconds = (performance.now() - begun) / 1000;
    const speed = ((samples - first) / core.sampleRate / seconds) * 100;
    await say(
      `  in real time: ${speed.toFixed(1)} % of the console's speed, ${((pictures - before) / seconds).toFixed(1)} ` +
        `pictures a second, the sound broke off ${silences} times`,
    );
    return times;
  };
  const oneByOne = async (count) => {
    const times = [];
    while (times.length < count) {
      times.push(runField(true));
      // The browser needs a moment for what was drawn, as between two pictures of a screen.
      await refresh();
    }
    return times;
  };

  for (let pass = 0; pass < Number(settings.passes); pass++) {
    const times = await (settings.real ? inRealTime : oneByOne)(Number(settings.fields));
    const sorted = times.toSorted((a, b) => a - b);
    const mean = times.reduce((sum, time) => sum + time, 0) / times.length;
    const [p99, worst] = [sorted[Math.floor(times.length * 0.99)], sorted.at(-1)];
    const late = times.filter((time) => time > 1000 / 60).length;
    const pairs = times.slice(1).map((time, i) => time + times[i]);
    const slow = pairs.filter((time) => time > 2000 / 60).length;
    if (pass === 0) await say(`the first fields: ${times.slice(0, 4).map((time) => time.toFixed(0)).join(", ")} ms`);
    await say(
      `${mean.toFixed(2)} ms a field, p99 ${p99.toFixed(1)}, worst ${worst.toFixed(1)}, ` +
        `${late} of ${times.length} over 16.7, ${slow} pairs over 33.3; core ${heap()} MB, ${await (await fetch("/memory")).text()}`,
    );
  }
  await say(`${pictures} pictures, ${waits} waits for the graphics card`);
  if (settings.sound) await post("/sound", new Blob(sound));
  if (settings.cardout) await post("/cardout", core.readMemory("saveFile"));
  if (settings.shot) await post("/shot", await painter.screenshot());
  if (settings.save) {
    const start = performance.now();
    const bytes = await core.saveState();
    if (!bytes) throw new Error("no state");
    await say(`a state of ${bytes.length} bytes after ${(performance.now() - start).toFixed(0)} ms`);
    await post("/save", bytes);
    if (!core.loadState(bytes)) throw new Error("its own state does not fit");
    const again = await core.saveState();
    await say(`saved again after loading, the same: ${again?.every((byte, i) => byte === bytes[i])}`);
  }
}

run().then(() => post("/end"), (error) => post("/end", String(error.stack ?? error)));
