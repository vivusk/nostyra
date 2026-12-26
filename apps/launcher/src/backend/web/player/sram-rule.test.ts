// node --test: the D7 SRAM file rule (phase 06 table), one test per row.
import assert from "node:assert/strict";
import { test } from "node:test";
import { sramInFile, sramToLoad, sramToWrite } from "./sram-rule.ts";

test("no file: nothing to load, the first write creates save.srm", () => {
  const facts = { webSramExists: false, sramLength: null, unsettledSram: null };
  assert.equal(sramToLoad(facts), null);
  assert.equal(sramToWrite(facts, 8192), "sram");
});

test("save.srm of the web core's length: loaded and written back (shared with the desktop)", () => {
  const facts = { webSramExists: false, sramLength: 8192, unsettledSram: null };
  assert.equal(sramToLoad(facts), "sram");
  assert.equal(sramToWrite(facts, 8192), "sram");
});

test("save.srm of another length: loaded, but the web writes save.web.srm", () => {
  const facts = { webSramExists: false, sramLength: 8192, unsettledSram: null };
  assert.equal(sramToWrite(facts, 2048), "webSram");
});

test("save.web.srm exists: loaded first and kept as the web's file", () => {
  const facts = { webSramExists: true, sramLength: 8192, unsettledSram: null };
  assert.equal(sramToLoad(facts), "webSram");
  assert.equal(sramToWrite(facts, 8192), "webSram");
  assert.equal(sramToLoad({ webSramExists: true, sramLength: null, unsettledSram: null }), "webSram");
});

const MIB = 1 << 20;

test("a core that learns the size from the game keeps to save.srm, whatever the length", () => {
  const facts = { webSramExists: false, sramLength: 8192, unsettledSram: MIB };
  assert.equal(sramToLoad(facts), "sram");
  for (const length of [512, 8192, 65536, MIB]) assert.equal(sramToWrite(facts, length), "sram");
  // A file that the browser's other core had to split off stays in use.
  assert.equal(sramToWrite({ ...facts, webSramExists: true }, 8192), "webSram");
});

test("memory of an unknown size is written at the length of the file, if nothing is behind it", () => {
  const memory = new Uint8Array(MIB).fill(0xff);
  memory[8191] = 7;
  assert.deepEqual(sramInFile(memory, 8192, MIB), memory.subarray(0, 8192));
  assert.equal(sramInFile(memory, 512, MIB), memory);
  assert.equal(sramInFile(memory, null, MIB), memory);
  assert.equal(sramInFile(memory, 2 * MIB, MIB), memory);
});

test("memory of a known size is written whole", () => {
  const memory = new Uint8Array(65536).fill(0xff);
  assert.equal(sramInFile(memory, 8192, MIB), memory);
  assert.equal(sramInFile(memory, 8192, null), memory);
});
