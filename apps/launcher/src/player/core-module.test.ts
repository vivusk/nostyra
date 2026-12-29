// node --test: the real cores through the web player's functions, with the project's own
// test games. Skipped without the built cores (scripts/build-web-cores.*).
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { CoreModule, type CoreGlue } from "./core-module.ts";

const here = import.meta.dirname;
const rom = (name: string) => new Uint8Array(readFileSync(`${here}/../../../../test-assets/roms/${name}`));

async function load(stem: string, game: string, onDemand: string[] = []): Promise<CoreModule> {
  const module = await WebAssembly.compile(readFileSync(`${here}/cores/${stem}.wasm`));
  const files = onDemand.map(rom);
  const core = await CoreModule.create(module, (number, offset, size) => files[number].subarray(offset, offset + size));
  core.setTime(new Date("2026-12-25T12:00:00Z"));
  onDemand.forEach((name, number) => core.addFile(number, `/game/${name}`, files[number].length));
  core.start(`/game/${game}`, onDemand.length ? new Uint8Array() : rom(game));
  return core;
}

const DC_DISC = ["nostyra-test-dc.gdi", ...["1).bin", "2).raw", "3).bin"].map((track) => `nostyra-test-dc (Track ${track}`)];
const PSP_GAMES = ["nostyra-test-psp.iso", "nostyra-test-psp.cso", "nostyra-test-psp/EBOOT.PBP"];

const GAMES: [string, string, string[]?][] = [
  ["nostyra_snes_libretro", "nostyra-test.sfc"],
  ["nostyra_nes_libretro", "nostyra-test.nes"],
  ["nostyra_gb_libretro", "nostyra-test.gb"],
  ["nostyra_gb_libretro", "nostyra-test.gbc"],
  ["nostyra_gba_libretro", "nostyra-test.gba"],
  ["nostyra_sega_libretro", "nostyra-test.gen"],
  ["nostyra_sega_libretro", "nostyra-test.sms"],
  ["nostyra_sega_libretro", "nostyra-test.gg"],
  ["nostyra_sega_libretro", "nostyra-test.sg"],
  ["nostyra_atari_libretro", "nostyra-test.a26"],
  ["nostyra_atari_libretro", "nostyra-test.a78"],
  ["nostyra_lynx_libretro", "nostyra-test.lnx"],
  ["nostyra_psx_libretro", "nostyra-test-psx.cue", ["nostyra-test-psx.cue", "nostyra-test-psx.bin"]],
  ["nostyra_nds_libretro", "nostyra-test.nds"],
  ["nostyra_n64_libretro", "nostyra-test.z64"],
  ["nostyra_dreamcast_libretro", DC_DISC[0], DC_DISC],
  ...PSP_GAMES.map((game): [string, string, string[]] => ["nostyra_psp_libretro", game, [game]]),
];

for (const [stem, game, files] of GAMES) {
  const skip = !existsSync(`${here}/cores/${stem}.wasm`) && "core not built";
  test(`${game} runs, and its states go on the same`, { skip }, async () => {
    const core = await load(stem, game, files);
    assert.deepEqual(core.describe().name, stem.replace("_libretro", ""));
    assert.match(core.describe().version, /^\d+\.\d+\.\d+$/);
    assert.ok(core.fps > 45 && core.fps < 80);
    let samples = 0;
    for (let frame = 0; frame < 120; frame++) {
      core.setPad(0, { buttons: frame % 20 < 5 ? 1 << 3 : 0, sticks: [0, 0, 0, 0] });
      core.run(true, true);
      samples += core.samples().length / 2;
    }
    const seconds = 120 / core.fps;
    assert.ok(Math.abs(samples / (core.sampleRate * seconds) - 1) < 0.02, `${samples} samples`);
    const { pixels, width, height } = core.picture();
    // The Lynx game is held upright.
    assert.ok(width >= 102 && height >= 100 && pixels.length === width * height * 4);
    assert.ok(pixels.every((value, i) => i % 4 !== 3 || value === 255), "no pixel is transparent");
    if (!game.includes("psx")) assert.ok(pixels.some((value, i) => i % 4 !== 3 && value > 0), "the picture is not black");

    const state = await core.saveState();
    assert.ok(state);
    const goOn = () => {
      for (let frame = 0; frame < 30; frame++) core.run(frame === 29, true);
      return core.saveState();
    };
    const first = await goOn();
    assert.notDeepEqual(first, state);
    assert.ok(core.loadState(state));
    assert.deepEqual(await goOn(), first);
    assert.equal(core.loadState(new Uint8Array(50)), false);
  });
}

test("battery RAM goes in and out", { skip: !existsSync(`${here}/cores/nostyra_snes_libretro.wasm`) && "core not built" }, async () => {
  const core = await load("nostyra_snes_libretro", "nostyra-test.sfc");
  const memory = core.readMemory("battery");
  assert.ok(memory);
  assert.ok(core.writeMemory("battery", memory.map((_, i) => i % 256)));
  assert.deepEqual(core.readMemory("battery"), memory.map((_, i) => i % 256));
  assert.equal(core.readMemory("saveFile"), null);
});

const noDreamcast = !existsSync(`${here}/cores/nostyra_dreamcast_libretro.wasm`) && "core not built";

test("the Dreamcast's four memory cards go in and out under the names of their files", { skip: noDreamcast }, async () => {
  const start = () => load("nostyra_dreamcast_libretro", DC_DISC[0], DC_DISC);
  let core = await start();
  const names = core.namedFiles();
  assert.deepEqual(names, ["A1", "B1", "C1", "D1"].map((slot) => `NSTY-00001.${slot}.bin`));
  assert.deepEqual([core.readMemory("battery"), core.readMemory("saveFile")], [null, null]);
  const cards = names.map((_, index) => core.readNamedFile(index));
  assert.ok(cards.every((card) => card.length === 0x20000));
  const written = cards.map((card, index) => card.map((byte, at) => (at < 0x1000 ? index + 1 : byte)));
  core = await start();
  written.forEach((card, index) => assert.ok(core.writeNamedFile(index, card)));
  core.run(true, true);
  written.forEach((card, index) => assert.ok(Buffer.from(core.readNamedFile(index)).equals(card), names[index]));
  assert.equal(core.writeNamedFile(0, new Uint8Array(100)), false);
  assert.equal(core.writeNamedFile(4, written[0]), false);
});

test("the Dreamcast feels the stick and the triggers, which are buttons here", { skip: noDreamcast }, async () => {
  const core = await load("nostyra_dreamcast_libretro", DC_DISC[0], DC_DISC);
  const picture = (buttons: number, x: number) => {
    core.setPad(0, { buttons, sticks: [x, 0, 0, 0] });
    for (let frame = 0; frame < 10; frame++) core.run(true, false);
    const { pixels, width, height } = core.picture();
    const at = (line: number) => [...pixels.slice(width * line * 4, width * line * 4 + 3)].map((value) => value > 200);
    return [at(10), at(height - 10)];
  };
  for (let frame = 0; frame < 60; frame++) core.run(false, false);
  const [red, green, yellow, white] = [[true, false, false], [false, true, false], [true, true, false], [true, true, true]];
  assert.deepEqual(picture(0, 0)[0], red);
  assert.deepEqual(picture(1 << 0, 0)[0], green);
  assert.deepEqual(picture(1 << 13, 0)[0], yellow);
  assert.deepEqual(picture(0, 0x7fff)[1], white);
});

const noNds = !existsSync(`${here}/cores/nostyra_nds_libretro.wasm`) && "core not built";

test("the pen presses on the lower screen of the Nintendo DS", { skip: noNds }, async () => {
  const core = await load("nostyra_nds_libretro", "nostyra-test.nds");
  assert.ok(core.hasPointer);
  const lower = (at: readonly [number, number] | null) => {
    core.setPointer(at);
    for (let frame = 0; frame < 8; frame++) core.run(true, false);
    const { pixels, width, height } = core.picture();
    assert.deepEqual([width, height], [256, 384]);
    return pixels.slice(width * 200 * 4, width * 200 * 4 + 2).join();
  };
  const free = lower(null);
  const [left, right] = [lower([-0x4000, 0x4000]), lower([0x4000, 0x4000])];
  assert.notEqual(left, free);
  assert.notEqual(left, right);
  assert.equal(lower([0, -0x4000]), free, "the upper screen feels nothing");
});

/** The length changes in the middle of the game (src/backend/web/player/sram-rule.ts). */
test("the Nintendo DS core learns from the game how large its save memory is", { skip: noNds }, async () => {
  const [settled, unsettled] = [8192, 1 << 20];
  let core = await load("nostyra_nds_libretro", "nostyra-test-save.nds");
  assert.equal(core.readMemory("battery")?.length, unsettled);
  for (let frame = 0; frame < 120; frame++) core.run(false, false);
  const saved = core.readMemory("battery");
  assert.deepEqual([saved?.length, saved?.[0], saved?.[1]], [settled, 1, 0xa5]);
  // The next start counts on from the file.
  core = await load("nostyra_nds_libretro", "nostyra-test-save.nds");
  assert.ok(saved && core.writeMemory("battery", saved));
  for (let frame = 0; frame < 120; frame++) core.run(false, false);
  assert.equal(core.readMemory("battery")?.[0], 2);
});

const noPsp = !existsSync(`${here}/cores/nostyra_psp_libretro.wasm`) && "core not built";

test("the PSP feels the cross and the stick, and its picture is wide", { skip: noPsp }, async () => {
  const core = await load("nostyra_psp_libretro", "nostyra-test-psp.iso", ["nostyra-test-psp.iso"]);
  const picture = (buttons: number, x: number) => {
    core.setPad(0, { buttons, sticks: [x, 0, 0, 0] });
    for (let frame = 0; frame < 10; frame++) core.run(true, false);
    const { pixels, width, height } = core.picture();
    assert.deepEqual([width, height], [480, 272]);
    const at = (line: number) => [...pixels.slice(width * line * 4, width * line * 4 + 3)].map((value) => value > 200);
    return [at(10), at(height - 10)];
  };
  assert.ok(Math.abs(core.aspectRatio - 480 / 272) < 0.001);
  for (let frame = 0; frame < 60; frame++) core.run(false, false);
  const [red, green, yellow] = [[true, false, false], [false, true, false], [true, true, false]];
  assert.deepEqual(picture(0, 0)[0], red);
  assert.deepEqual(picture(1 << 0, 0)[0], green);
  assert.deepEqual(picture(0, 0x7fff)[1], yellow);
});

/** PARAM.SFO of a save that says it is encrypted, as PPSSPP writes them. */
function encryptedSfo(sfo: Uint8Array): Uint8Array {
  const [bytes, view] = [sfo.slice(), new DataView(sfo.buffer, sfo.byteOffset)];
  const [keys, values, count] = [8, 12, 16].map((at) => view.getUint32(at, true));
  for (let entry = 20; entry < 20 + count * 16; entry += 16) {
    const key = Buffer.from(sfo.subarray(keys + view.getUint16(entry, true)));
    if (key.subarray(0, 16).toString() === "SAVEDATA_PARAMS\0") bytes[values + view.getUint32(entry + 12, true)] = 0x41;
  }
  assert.notDeepEqual(bytes, sfo);
  return bytes;
}

test("the PSP leaves encrypted saves alone and says so", { skip: noPsp }, async () => {
  const start = () => load("nostyra_psp_libretro", "nostyra-test-psp.iso", ["nostyra-test-psp.iso"]);
  let core = await start();
  core.writeFiles([]);
  for (let frame = 0; frame < 120; frame++) core.run(false, false);
  const theirs = core.readFiles().map((file) => ({ ...file, bytes: file.path.endsWith(".SFO") ? encryptedSfo(file.bytes) : file.bytes }));
  core = await start();
  core.writeFiles(theirs);
  let message: string | null = null;
  for (let frame = 0; frame < 120; frame++) {
    core.run(false, false);
    message ??= core.takeMessage();
  }
  assert.match(message ?? "", /encrypted/);
  assert.deepEqual([core.readFiles(), core.filesVersion], [theirs, 0]);
});

/** The game saves once by itself when it starts. */
test("the files on the memory stick of the PSP go in and out", { skip: noPsp }, async () => {
  const start = () => load("nostyra_psp_libretro", "nostyra-test-psp.iso", ["nostyra-test-psp.iso"]);
  let core = await start();
  core.writeFiles([]);
  assert.deepEqual([core.readFiles(), core.filesVersion], [[], 0]);
  for (let frame = 0; frame < 120; frame++) core.run(false, false);
  const files = core.readFiles();
  const save = "PSP/SAVEDATA/NSTY00001DATA00";
  assert.deepEqual(files.map(({ path }) => path), [`${save}/DATA.BIN`, `${save}/PARAM.SFO`]);
  assert.ok(core.filesVersion > 0 && files.every(({ bytes }) => bytes.length > 0));
  assert.ok(Math.abs(files[0].time - Date.parse("2026-12-25T12:00:00Z") / 1000) < 60, `${files[0].time}`);

  core = await start();
  const old = [...files, { path: "PSP/SAVEDATA/EMPTY/\u00e9", time: 12.5, bytes: new Uint8Array() }];
  core.writeFiles([...old, { path: "../out", time: 0, bytes: new Uint8Array(3) }]);
  const back = core.readFiles().sort((a, b) => a.path.length - b.path.length);
  assert.deepEqual(back.map(({ path }) => path).sort(), old.map(({ path }) => path).sort());
  assert.deepEqual([back[0].time, back[0].bytes.length], [12, 0]);
  assert.deepEqual(back.find(({ path }) => path === files[0].path), files[0]);
  assert.equal(core.filesVersion, 0);
  assert.throws(() => core.writeFiles([{ path: "PSP/A", time: 0, bytes: new Uint8Array((64 << 20) + 1) }]), /memory stick/);
});

/** Its pictures need WebGPU: crates/nostyra-gamecube/examples/web/browser.mjs. */
test("the GameCube core comes with its glue, and does not start without WebGPU", { skip: !existsSync(`${here}/cores/nostyra_gamecube_libretro.js`) && "core not built" }, async () => {
  const glue = (await import(pathToFileURL(`${here}/cores/nostyra_gamecube_libretro.js`).href)) as CoreGlue;
  const module = await WebAssembly.compile(readFileSync(`${here}/cores/nostyra_gamecube_libretro.wasm`));
  const game = rom("nostyra-test.dol");
  const core = await CoreModule.create(module, (_, offset, size) => game.subarray(offset, offset + size), glue);
  assert.equal(core.describe().name, "nostyra_gamecube");
  assert.equal(core.picture(), null);
  core.addFile(0, "/game/nostyra-test.dol", game.length);
  assert.throws(() => core.start("/game/nostyra-test.dol", new Uint8Array()), /graphics card/);
});

test("a file that is no game is refused with a reason", { skip: !existsSync(`${here}/cores/nostyra_gb_libretro.wasm`) && "core not built" }, async () => {
  await assert.rejects(load("nostyra_gb_libretro", "README.txt"), /cannot run/);
});
