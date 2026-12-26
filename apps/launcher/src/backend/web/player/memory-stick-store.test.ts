// node --test against the real rule (scripts/build-web-wasm.* first): the files of a memory
// stick in a folder where a write can stop after every single step.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import type { KeptFile } from "../../../player/core-module.ts";
import * as wasm from "../wasm-pkg/nostyra_web.js";
import { crc32Update } from "./crc32-stream.ts";
import { MemoryStickStore, type StickFolder, type StickRule } from "./memory-stick-store.ts";

wasm.initSync({ module: readFileSync(new URL("../wasm-pkg/nostyra_web_bg.wasm", import.meta.url)) });
const names = JSON.parse(wasm.data_file_names());
const rule: StickRule = {
  saveOf: wasm.stick_save_key,
  crc32: (bytes) => crc32Update(0, bytes),
  coreWrite: names.stickCoreWrite,
  webWrite: names.stickWebWrite,
};
const DIR = "saves/psp/Game [6B47BB75]";
const JOURNAL = `${DIR}/memory-stick.web.tmp`;

type Files = Record<string, string>;
const text = new TextEncoder();
const kept = (files: Files): KeptFile[] => Object.entries(files).map(([path, bytes]) => ({ path, time: 0, bytes: text.encode(bytes) }));

/** A folder as `DataDir` shows it. `steps`: how many changes still work; then the page is
 *  closed (`isClosed`), or one change fails and the next ones work again. */
class FakeFolder {
  files = new Map<string, Uint8Array>();
  folders = new Set<string>();
  steps = Infinity;
  isClosed = false;

  static of(files: Files): FakeFolder {
    const folder = new FakeFolder();
    for (const [path, bytes] of Object.entries(files)) folder.put(`${DIR}/${path}`, text.encode(bytes));
    return folder;
  }

  put(path: string, bytes: Uint8Array): void {
    this.files.set(path, bytes);
    for (let end = path.lastIndexOf("/"); end > 0; end = path.lastIndexOf("/", end - 1)) this.folders.add(path.slice(0, end));
  }

  private step(): void {
    if (this.steps > 0) this.steps -= 1;
    else {
      if (!this.isClosed) this.steps = Infinity;
      throw new Error("no more");
    }
  }

  private look(): void {
    if (this.isClosed && this.steps === 0) throw new Error("closed");
  }

  async exists(path: string): Promise<boolean> {
    this.look();
    return this.files.has(path);
  }

  async readFile(path: string): Promise<File | null> {
    this.look();
    const bytes = this.files.get(path);
    return bytes ? new File([bytes as BlobPart], "x", { lastModified: 5000 }) : null;
  }

  async writeFile(path: string, data: unknown): Promise<void> {
    const bytes = new Uint8Array(await new Blob([data as BlobPart]).arrayBuffer());
    const isNew = !this.files.has(path);
    this.step();
    // The browser makes a new file empty first.
    if (isNew) this.put(path, new Uint8Array());
    try {
      this.step();
    } catch (error) {
      if (isNew && !this.isClosed) this.files.delete(path);
      throw error;
    }
    this.put(path, bytes);
  }

  async remove(path: string): Promise<void> {
    this.step();
    if (!this.files.delete(path) && this.folders.has(path)) {
      assert.deepEqual(await this.list(path), []);
      this.folders.delete(path);
    }
  }

  async list(path = ""): Promise<{ name: string; kind: FileSystemHandleKind }[]> {
    this.look();
    const inside = (kind: FileSystemHandleKind) => (full: string) => ({ name: full.slice(path.length + 1), kind, full });
    const all = [...[...this.files.keys()].map(inside("file")), ...[...this.folders].map(inside("directory"))];
    return all.filter(({ full, name }) => full.startsWith(`${path}/`) && name && !name.includes("/"));
  }

  /** Reopens the page. */
  reopened(): FakeFolder {
    const folder = new FakeFolder();
    [folder.files, folder.folders] = [new Map(this.files), new Set(this.folders)];
    return folder;
  }

  content(): Files {
    const files = [...this.files].map(([path, bytes]) => [path.slice(DIR.length + 1), new TextDecoder().decode(bytes)]);
    return Object.fromEntries(files.sort(([a], [b]) => (a < b ? -1 : 1)));
  }

  saves(): string[] {
    return [...this.folders].filter((path) => /\/SAVEDATA\/[^/]+$/.test(path)).map((path) => path.slice(path.lastIndexOf("/") + 1)).sort();
  }
}

const storeOf = (folder: FakeFolder) => new MemoryStickStore(folder as StickFolder, DIR, rule);

/** Loads the game, whose core takes all files, or those it knows. */
async function started(folder: FakeFolder, known?: string[]) {
  const store = storeOf(folder);
  const opened = await store.open(null);
  store.startFrom(opened.files.filter(({ path }) => !known || known.includes(path)));
  return { store, ...opened };
}

const S = "PSP/SAVEDATA";
const OLD: Files = {
  [`${S}/GAME0/DATA.BIN`]: "old data",
  [`${S}/GAME0/ICON0.PNG`]: "icon",
  [`${S}/GAME0/PARAM.SFO`]: "old sfo",
  [`${S}/GAME1/DATA.BIN`]: "stays",
  [`${S}/GONE/DATA.BIN`]: "gone",
  [`${S}/GONE/deep/er/A`]: "gone too",
};
const NEW: Files = {
  "PSP/GAME/NOSTYRA/SAVE.DAT": "homebrew",
  [`${S}/GAME0/DATA.BIN`]: "new data!",
  [`${S}/GAME0/EMPTY`]: "",
  [`${S}/GAME0/MORE.BIN`]: "added",
  [`${S}/GAME0/PARAM.SFO`]: "new sfo",
  [`${S}/GAME1/DATA.BIN`]: "stays",
  [`${S}/GAME2/DATA.BIN`]: "second save",
};
const NEWER: Files = { ...NEW, [`${S}/GAME0/DATA.BIN`]: "newer", [`${S}/GAME0/PARAM.SFO`]: "newer sfo" };

/** `run` with a page that is closed after each number of steps. */
async function closedAfterEachStep(files: Files, run: (folder: FakeFolder) => Promise<unknown>, check: (folder: FakeFolder, step: number) => Promise<void>) {
  for (let step = 0; ; step += 1) {
    const folder = FakeFolder.of(files);
    [folder.steps, folder.isClosed] = [step, true];
    const isDone = await run(folder).then(() => true, () => false);
    await check(folder.reopened(), step);
    if (isDone) return step;
  }
}

test("a page closed after any step leaves the old or the new files, also if finishing them is closed again", async () => {
  for (const [old, now] of [[OLD, NEW], [NEW, OLD], [{}, NEW], [NEW, {}], [NEW, NEWER]]) {
    const outcomes: boolean[] = [];
    const steps = await closedAfterEachStep(
      old,
      async (folder) => (await started(folder)).store.write(kept(now)),
      async (folder) => {
        const once = folder.reopened();
        const { asides } = await started(once);
        const isNew = JSON.stringify(once.content()) === JSON.stringify(now);
        outcomes.push(isNew);
        assert.deepEqual(once.content(), isNew ? now : old);
        assert.deepEqual(once.saves(), FakeFolder.of(isNew ? now : old).saves(), "no save without files");
        assert.deepEqual(asides, []);
        await closedAfterEachStep({}, async (empty) => {
          [empty.files, empty.folders] = [new Map(folder.files), new Set(folder.folders)];
          await started(empty);
        }, async (again) => {
          const { files } = await started(again);
          assert.deepEqual(again.content(), isNew ? now : old);
          assert.deepEqual(files.map(({ path }) => path).sort(), Object.keys(again.content()));
        });
      },
    );
    assert.ok(steps > 4 && !outcomes[0] && outcomes[steps]);
    assert.equal(outcomes.lastIndexOf(false) + 1, outcomes.indexOf(true), "once new, always new");
  }
});

test("a write that fails at any step goes on with the next try, also with newer files", async () => {
  for (const next of [NEW, NEWER]) {
    for (let step = 0, isDone = false; !isDone; step += 1) {
      const folder = FakeFolder.of(OLD);
      const { store } = await started(folder);
      folder.steps = step;
      isDone = await store.write(kept(NEW)).then(() => true, () => false);
      folder.steps = Infinity;
      await store.write(kept(next));
      assert.deepEqual([folder.content(), store.isUnfinished, store.aside], [next, false, null], `step ${step}`);
    }
  }
});

test("what is parked after a failure is carried out later, on top of an unfinished journal", async () => {
  let parkedTimes = 0;
  for (let step = 0, isDone = false; !isDone; step += 1) {
    const folder = FakeFolder.of(OLD);
    const { store } = await started(folder);
    folder.steps = step;
    isDone = await store.write(kept(NEW)).then(() => true, () => false);
    folder.steps = Infinity;
    const rest = store.unwritten(kept(NEWER));
    assert.ok(rest?.saves.includes(`${S}/GAME0`));
    const later = folder.reopened();
    // Like the launcher's Retry; a second time changes nothing.
    assert.equal(await storeOf(later).takeOver(rest.journal), true);
    assert.deepEqual(later.content(), NEWER);
    assert.equal(await storeOf(later).takeOver(rest.journal), true);
    // Or at the next start of the game.
    const { files, asides } = await storeOf(folder).open(rest.journal);
    assert.deepEqual([folder.content(), asides, files.length], [NEWER, [], Object.keys(NEWER).length]);
    parkedTimes += 1;
  }
  assert.ok(parkedTimes > 4);
  const { store } = await started(FakeFolder.of(NEW));
  assert.equal(store.unwritten(kept(NEW)), null);
});

test("files that somebody else has changed are never written over", async () => {
  const changes: [string, (folder: FakeFolder) => void][] = [
    ["changed", (folder) => folder.put(`${DIR}/${S}/GAME0/DATA.BIN`, text.encode("theirs"))],
    ["not one of those that we write", (folder) => folder.put(`${DIR}/${S}/GAME0/ICON0.PNG`, text.encode("theirs"))],
    ["deleted", (folder) => folder.files.delete(`${DIR}/${S}/GAME0/PARAM.SFO`)],
    ["added", (folder) => folder.put(`${DIR}/${S}/GAME2/DATA.BIN`, text.encode("theirs"))],
  ];
  const now = { ...NEW, [`${S}/GAME0/ICON0.PNG`]: "icon" };
  for (const [what, change] of changes) {
    // While the game runs.
    const folder = FakeFolder.of(OLD);
    const { store } = await started(folder);
    change(folder);
    const theirs = folder.content();
    await store.write(kept(now));
    const aside = store.aside;
    assert.ok(aside && /^memory-stick\.conflict-\d+$/.test(aside), what);
    const check = () => {
      const { [aside]: journal, ...rest } = folder.content();
      assert.deepEqual(rest, theirs, what);
      return journal;
    };
    assert.match(check(), /^NMS1.*new data!.*homebrew|^NMS1.*homebrew.*new data!/s);
    await store.write(kept(NEWER));
    assert.match(check(), /newer sfo/);
    assert.match(check(), /homebrew/, "everything of this session");

    // After the page was closed with a complete journal, at every step.
    await closedAfterEachStep(
      OLD,
      async (closed) => (await started(closed)).store.write(kept(now)),
      async (closed) => {
        if (!closed.files.get(JOURNAL)?.length) return;
        change(closed);
        const { [JOURNAL.slice(DIR.length + 1)]: journal, ...before } = closed.content();
        const { asides } = await started(closed);
        assert.equal(asides.length, 1, what);
        assert.deepEqual(closed.content(), { ...before, [asides[0]]: journal });
        // A parked one, as Retry sees it, then at the start.
        const parked = new Blob([closed.files.get(`${DIR}/${asides[0]}`) as BlobPart]);
        const untouched = closed.content();
        assert.equal(await storeOf(closed).takeOver(parked), false);
        assert.deepEqual(closed.content(), untouched);
        assert.equal((await storeOf(closed).open(parked)).asides.length, 1);
      },
    );
  }
});

test("a write of another browser is finished first, and only what fits it is written", async () => {
  const folder = FakeFolder.of(OLD);
  const { store } = await started(folder);
  const other = await started(FakeFolder.of(OLD));
  const theirs = { ...OLD, [`${S}/GAME1/DATA.BIN`]: "theirs" };
  folder.put(JOURNAL, new Uint8Array(await other.store.unwritten(kept(theirs))!.journal.arrayBuffer()));
  await store.write(kept({ ...OLD, [`${S}/GAME0/DATA.BIN`]: "ours" }));
  assert.deepEqual(folder.content(), { ...theirs, [`${S}/GAME0/DATA.BIN`]: "ours" });
  assert.equal(store.aside, null);
});

test("only saves are read, written and deleted", async () => {
  const others: Files = {
    "nostyra-auto.state": "state",
    "PSP/GAME/ULUS10041/ADDON.BIN": "large",
    "PSP/SYSTEM/CACHE/X/A": "cache",
    [`${S}/GAME0/DATA.BIN.crswap`]: "left by the browser",
  };
  const folder = FakeFolder.of({ ...OLD, ...others });
  // The core has not understood one file.
  const strange = `${S}/GAME1/DATA.BIN`;
  const { store, files } = await started(folder, Object.keys(OLD).filter((path) => path !== strange));
  assert.deepEqual(files.map(({ path }) => path).sort(), Object.keys(OLD));
  assert.deepEqual([files[0].time, store.keeps("PSP/PHOTO/A.PNG")], [5, false]);
  await store.write(kept({ "PSP/PHOTO/A.PNG": "photo", [`${S}/GAME0/DATA.BIN`]: "all that is left" }));
  const expected = { ...others, [strange]: "stays", [`${S}/GAME0/DATA.BIN`]: "all that is left" };
  assert.deepEqual(folder.content(), expected);
  assert.equal(store.aside, null);
});

test("damaged journals are kept, and the desktop's interrupted write stops the start", async () => {
  const { store } = await started(FakeFolder.of(OLD));
  const journal = new Uint8Array(await store.unwritten(kept(NEW))!.journal.arrayBuffer());
  const open = async (bytes: Uint8Array) => {
    const folder = FakeFolder.of(OLD);
    folder.put(JOURNAL, bytes);
    const { asides } = await started(folder);
    assert.ok(!folder.files.has(JOURNAL));
    return { asides: asides.length, content: folder.content() };
  };
  // Cut off: it was never complete, so nothing has been touched.
  for (let length = 0; length < journal.length; length += 1) {
    assert.deepEqual(await open(journal.slice(0, length)), { asides: 0, content: OLD }, `${length}`);
  }
  const damaged = journal.slice();
  damaged[damaged.length - 1] ^= 1;
  const outside = `[{"path":"../../../config/global.toml","old":null,"now":0,"size":0}]`;
  const crafted = [`[1]`, `{}`, `null`, outside].map((list) => new Uint8Array([...text.encode("NMS1"), list.length, 0, 0, 0, ...text.encode(list)]));
  for (const bytes of [damaged, new Uint8Array([...journal, 0]), text.encode("something else"), new Uint8Array(50), ...crafted]) {
    const { asides, content } = await open(bytes);
    assert.equal(asides, 1);
    assert.deepEqual(Object.keys(content).length, Object.keys(OLD).length + 1);
  }
  const folder = FakeFolder.of({ ...OLD, "complete.nostyra.tmp": "end" });
  folder.put(JOURNAL, journal);
  const before = folder.content();
  await assert.rejects(storeOf(folder).open(null), /desktop app/);
  assert.deepEqual(folder.content(), before);
});
