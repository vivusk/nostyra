// node --test: the file calls of the sync module on folders in memory.
import assert from "node:assert/strict";
import { test } from "node:test";
import { FakeDirectory } from "./fake-directory.ts";
import { errorCode, HostFiles, OP, type Answer } from "./host-files.ts";

const NONE = new Uint8Array();
const bytes = (text: string) => new TextEncoder().encode(text);
const text = (answer: Answer) => new TextDecoder().decode(answer as Uint8Array);

function setUp() {
  const [data, notes] = [new FakeDirectory(), new FakeDirectory()];
  const files = new HostFiles([
    { at: "/data", dir: data.handle },
    { at: "/data/cloud", dir: notes.handle },
  ]);
  const code = (promise: Promise<unknown>) => promise.then(() => 0, errorCode);
  return { data, notes, files, code };
}

async function write(files: HostFiles, path: string, content: string) {
  const id = (await files.call(OP.create, path, NONE, 0)) as number;
  await files.call(OP.append, "", bytes(content), id);
  return id;
}

test("the longest mount that fits says which folder is meant", async () => {
  const { data, notes, files, code } = setUp();
  await files.call(OP.createDirs, "/data/cloud/base", NONE, 0);
  await files.call(OP.createDirs, "/data/saves/snes", NONE, 0);
  assert.deepEqual([...notes.entries.keys(), ...data.entries.keys()], ["base", "saves"]);
  for (const path of ["/other/x", "/database/x", "/data/../x", "/data/saves/.."]) {
    assert.equal(await code(files.call(OP.stat, path, NONE, 0)), 1, path);
  }
});

test("a new file appears whole, and only when it is committed", async () => {
  const { data, files } = setUp();
  data.put("save.srm", "old");
  const id = await write(files, "/data/save.srm", "new");
  assert.equal(data.text("save.srm"), "old");
  await files.call(OP.commit, "", NONE, id);
  assert.equal(data.text("save.srm"), "new");

  await files.call(OP.discard, "", NONE, await write(files, "/data/save.srm", "never"));
  await write(files, "/data/other.srm", "never");
  await files.discardAll();
  assert.deepEqual([...data.files().keys()], ["save.srm"]);
  assert.equal(data.text("save.srm"), "new");
});

test("size, time and kind; names of a folder", async () => {
  const { data, files, code } = setUp();
  data.put("saves/a é.srm", "12345");
  const stat = new DataView(((await files.call(OP.stat, "/data/saves/a é.srm", NONE, 0)) as Uint8Array<ArrayBuffer>).buffer);
  assert.deepEqual([stat.getFloat64(0, true), stat.getFloat64(8, true), stat.getUint8(16)], [5, 1_700_000_001_000, 1]);
  assert.equal(((await files.call(OP.stat, "/data/saves", NONE, 0)) as Uint8Array)[16], 2);
  assert.equal(((await files.call(OP.stat, "/data", NONE, 0)) as Uint8Array)[16], 2);
  data.at("saves/dir");
  assert.equal(text(await files.call(OP.list, "/data/saves", NONE, 0)), "\u0001a é.srm\0\u0002dir\0");
  assert.equal(await code(files.call(OP.list, "/data/none", NONE, 0)), 1);
  assert.equal(await code(files.call(OP.removeFile, "/data/saves", NONE, 0)), 8, "a folder is no file");
});

test("files are read in pieces", async () => {
  const { data, files } = setUp();
  const piece = 1024 * 1024;
  data.put("big", new Uint8Array(piece + 3).fill(7));
  const id = (await files.call(OP.openRead, "/data/big", NONE, 0)) as number;
  const lengths = [];
  for (const which of [0, 1, 2]) lengths.push(((await files.call(OP.readAt, "", NONE, which * 2 ** 32 + id)) as Uint8Array).length);
  assert.deepEqual(lengths, [piece, 3, 0]);
});

test("a move that finds no room keeps the source and what was there before", async () => {
  for (const steps of [0, 1]) {
    const { data, notes, files, code } = setUp();
    notes.put("staging/a", "new");
    data.put("a", "old");
    data.disk.steps = steps;
    for (const [to, left] of [["/data/a", "old"], ["/data/b", null]] as const) {
      assert.equal(await code(files.call(OP.rename, "/data/cloud/staging/a", bytes(to), 0)), 3);
      assert.equal(data.text(to.slice(6)), left);
      assert.equal(notes.text("staging/a"), "new");
    }
    data.disk.steps = Infinity;
    await files.call(OP.rename, "/data/cloud/staging/a", bytes("/data/a"), 0);
    assert.equal(data.text("a"), "new");
    assert.equal(notes.text("staging/a"), null);
  }
});
