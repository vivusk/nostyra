// node --test against the real names (scripts/build-web-wasm.* first).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import * as wasm from "../wasm-pkg/nostyra_web.js";
import { backUpStick, type StickCopyRule } from "./memory-stick-backup.ts";
import { closedAfterEachStep, DIR, FakeFolder, kept, type Files } from "./memory-stick-fake-folder.ts";

wasm.initSync({ module: readFileSync(new URL("../wasm-pkg/nostyra_web_bg.wasm", import.meta.url)) });
const CORE = "nostyra_psp";
const rule: StickCopyRule = {
  saveOf: wasm.stick_save_key,
  copyName: (path) => wasm.stick_copy_name(path, CORE),
  saveOfCopy: (name) => wasm.save_of_stick_copy(name, CORE),
};
const S = "PSP/SAVEDATA";
const STICK: Files = {
  "PSP/GAME/NOSTYRA/SAVE.DAT": "homebrew",
  [`${S}/GAME0/DATA.BIN`]: "encrypted",
  [`${S}/GAME0/PARAM.SFO`]: "by the desktop",
  [`${S}/GAME1/DATA.BIN`]: "second",
};
const copyOf = (path: string) => `${path.replaceAll("/", "%2F")}.before-import-${CORE}`;
const copies = (files: Files) => Object.fromEntries(Object.entries(files).map(([path, bytes]) => [copyOf(path), bytes]));

async function backUp(folder: FakeFolder): Promise<number> {
  const names = (await folder.list(DIR)).filter(({ kind }) => kind === "file").map(({ name }) => name);
  const stick = Object.fromEntries(Object.entries(folder.content()).filter(([path]) => wasm.stick_save_key(path)));
  return backUpStick(folder, DIR, names, kept(stick), rule);
}

test("each save is copied whole and once, as the desktop names it", async () => {
  const folder = FakeFolder.of({ ...STICK, "save.srm": "x" });
  assert.equal(await backUp(folder), 4);
  const all = { ...STICK, "save.srm": "x", ...copies(STICK) };
  assert.deepEqual(folder.content(), all);
  // What our core makes of the saves changes no copy; a new save gets its own.
  const later: Files = { [`${S}/GAME0/DATA.BIN`]: "ours", [`${S}/GAME0/NEW.BIN`]: "ours", [`${S}/GAME2/A`]: "new" };
  for (const [path, bytes] of Object.entries(later)) folder.put(`${DIR}/${path}`, new TextEncoder().encode(bytes));
  folder.put(`${DIR}/${S}/GAME3/A.nostyra.tmp`, new Uint8Array(1));
  assert.equal(await backUp(folder), 1);
  const { [`${S}/GAME3/A.nostyra.tmp`]: _, ...content } = folder.content();
  assert.deepEqual(content, { ...all, ...later, [copyOf(`${S}/GAME2/A`)]: "new" });
});

test("after an interruption at any step the next start has whole copies of the old saves", async () => {
  const steps = await closedAfterEachStep(STICK, backUp, async (folder) => {
    await backUp(folder);
    assert.deepEqual(folder.content(), { ...STICK, ...copies(STICK) });
  });
  assert.ok(steps > 12);
});

test("a copy that fails is told, leaves every save as it was, and is made at the next try", async () => {
  for (let step = 0, isDone = false; !isDone; step += 1) {
    const folder = FakeFolder.of(STICK);
    folder.steps = step;
    isDone = await backUp(folder).then(() => true, () => false);
    folder.steps = Infinity;
    for (const [path, bytes] of Object.entries(STICK)) assert.equal(folder.content()[path], bytes);
    await backUp(folder);
    assert.deepEqual(folder.content(), { ...STICK, ...copies(STICK) }, `step ${step}`);
  }
});
