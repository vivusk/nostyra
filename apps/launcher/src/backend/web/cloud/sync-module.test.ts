// The sync module itself, two browsers and one folder. Needs the built module
// (`scripts/build-web-wasm.sh`) and a Node that can suspend modules:
// node --experimental-wasm-jspi --test (package.json `test:cloud`); skipped otherwise.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";
import type { SyncAnswer, SyncRequest, UnitRef } from "./cloud-messages.ts";
import { FakeDirectory } from "./fake-directory.ts";
import { canSuspendModules, SyncModule } from "./sync-module.ts";

const MODULE = new URL("../wasm-cloud/nostyra_cloud.wasm", import.meta.url);
const skip = !canSuspendModules || !existsSync(MODULE);
const compiled = skip ? null : WebAssembly.compile(readFileSync(MODULE));

const DIR = "saves/snes/Game [6B47BB75]";
const unit: UnitRef = { kind: "game", system: "snes", sha1: "6b47bb75d16514b6a476aa0c73a683a2a4c18765", dir: DIR };

class Browser {
  data = new FakeDirectory();
  notes = new FakeDirectory();
  syncStates = true;
  readonly name: string;
  private readonly cloud: FakeDirectory;
  private readonly module: SyncModule;

  constructor(name: string, cloud: FakeDirectory, module: SyncModule) {
    [this.name, this.cloud, this.module] = [name, cloud, module];
  }

  static async start(name: string, cloud: FakeDirectory): Promise<Browser> {
    return new Browser(name, cloud, await SyncModule.load((await compiled) as WebAssembly.Module));
  }

  ask(request: SyncRequest): Promise<SyncAnswer> {
    const [data, notes, cloud] = [this.data.handle, this.notes.handle, this.cloud.handle];
    return this.module.run(request, { data, notes, backups: this.data.at("cloud/backups").handle, cloud });
  }

  get session() {
    return { accountId: "folder-1", deviceName: this.name, syncStates: this.syncStates };
  }

  sync(options: { beforePlay?: boolean; choice?: "keepLocal" | "useRemote" } = {}) {
    return this.ask({ kind: "sync", session: this.session, unit, beforePlay: options.beforePlay ?? false, choice: options.choice ?? null });
  }

  stop = () => this.module.stop();
  put = (file: string, content: string | Uint8Array) => this.data.put(`${DIR}/${file}`, content);
  text = (file: string) => this.data.text(`${DIR}/${file}`);
  backups = () => [...this.data.at("cloud/backups").files().values()].map((bytes) => new TextDecoder().decode(bytes));
}

async function two() {
  const cloud = new FakeDirectory();
  return { cloud, a: await Browser.start("Chrome on macOS", cloud), b: await Browser.start("Edge on Windows", cloud) };
}

const resumePoint = (browser: Browser, state: string, at: number) => {
  browser.put("nostyra-auto.state", state);
  browser.put("nostyra-auto.json", JSON.stringify({ core_name: "nostyra_snes", core_version: "1", created_at: at }));
};

test("saves and states go from one browser to the other", { skip }, async () => {
  const { cloud, a, b } = await two();
  assert.deepEqual(await a.ask({ kind: "check" }), { kind: "ready" });
  assert.deepEqual(await a.sync(), { kind: "synced", changedHere: false }, "nothing there yet");
  // Over 4 MiB a file goes over in pieces.
  const state = new Uint8Array(5_000_000).map((_, at) => at % 251);
  a.put("save.srm", "progress");
  a.put("nostyra-slot3.state", state);
  a.put("web-slot1.state", "other player");
  a.put("nostyra-slot3.png", "picture");
  a.put("slot1.state", "of a core for computers");
  assert.deepEqual(await a.sync(), { kind: "synced", changedHere: false });
  assert.deepEqual(await b.sync({ beforePlay: true }), { kind: "synced", changedHere: true });
  assert.equal(b.text("save.srm"), "progress");
  assert.deepEqual(b.data.files().get(`${DIR}/nostyra-slot3.state`), state);
  assert.equal(b.text("web-slot1.state"), "other player");
  assert.deepEqual([b.text("nostyra-slot3.png"), b.text("slot1.state")], [null, null]);
  assert.ok([...cloud.files().keys()].every((path) => path.startsWith("nostyra-cloud/v1/")), "only our folder");
  assert.ok([...b.notes.files().keys()].every((path) => !path.startsWith("staging")), "nothing is left over");
  assert.ok([...b.data.files().keys()].every((path) => path.startsWith("saves/")));

  assert.deepEqual(await b.ask({ kind: "pending", session: b.session, unit }), { kind: "pending", pending: false });
  b.put("save.srm", "more progress");
  assert.deepEqual(await b.ask({ kind: "pending", session: b.session, unit }), { kind: "pending", pending: true });
  const units: UnitRef[] = [{ kind: "coreChoices" }, unit];
  assert.deepEqual(await a.ask({ kind: "changed", session: a.session, units }), { kind: "changed", units: [] });
  assert.deepEqual(await b.sync(), { kind: "synced", changedHere: false });
  assert.deepEqual(await a.ask({ kind: "changed", session: a.session, units }), { kind: "changed", units: [1] });
  assert.deepEqual(await a.sync(), { kind: "synced", changedHere: true });
  assert.equal(a.text("save.srm"), "more progress");
  assert.deepEqual(a.backups(), ["progress"], "the replaced save is kept beside the saves");
});

test("two in-game saves are the player's choice, two resume points are not", { skip }, async () => {
  const { a, b } = await two();
  a.put("save.srm", "of a");
  b.put("save.srm", "of b");
  await a.sync();
  const asked = await b.sync({ beforePlay: true });
  assert.equal(asked.kind, "conflict");
  assert.deepEqual("files" in asked && [asked.files, asked.remoteDevice], [["save.srm"], "Chrome on macOS"]);
  assert.equal(b.text("save.srm"), "of b", "nothing happens before the answer");
  assert.equal((await b.sync({ choice: "keepLocal" })).kind, "synced");
  assert.equal((await a.sync()).kind, "synced");
  assert.equal(a.text("save.srm"), "of b");

  resumePoint(a, "older", 1_800_000_000);
  resumePoint(b, "newer", 1_800_000_009);
  assert.equal((await a.sync()).kind, "synced");
  assert.equal((await b.sync()).kind, "synced");
  assert.equal((await a.sync()).kind, "synced");
  assert.deepEqual([a.text("nostyra-auto.state"), b.text("nostyra-auto.state")], ["newer", "newer"]);
});

test("with states off nothing is deleted anywhere", { skip }, async () => {
  const { cloud, a, b } = await two();
  a.put("nostyra-slot1.state", "state");
  a.put("save.srm", "save");
  await a.sync();
  b.syncStates = false;
  await b.sync();
  assert.deepEqual([b.text("nostyra-slot1.state"), b.text("save.srm")], [null, "save"]);
  b.put("save.srm", "save 2");
  await b.sync();
  await a.sync();
  assert.equal(a.text("nostyra-slot1.state"), "state");
  b.syncStates = true;
  await b.sync();
  assert.equal(b.text("nostyra-slot1.state"), "state");
  assert.ok(cloud.files().size > 0);
});

test("the core chosen last counts on both", { skip }, async () => {
  const { a, b } = await two();
  const sync = (browser: Browser) =>
    browser.ask({ kind: "sync", session: browser.session, unit: { kind: "coreChoices" }, beforePlay: false, choice: null });
  a.data.put("config/core-choices/snes.json", '{"core":"nostyra_snes"}');
  await sync(a);
  b.data.disk.now();
  b.data.disk.now();
  b.data.put("config/core-choices/snes.json", '{"core":"snes9x"}');
  await sync(b);
  assert.deepEqual(await sync(a), { kind: "synced", changedHere: true });
  assert.equal(a.data.text("config/core-choices/snes.json"), '{"core":"snes9x"}');
});

test("a full disk or a stop leaves everything as it was", { skip }, async () => {
  const { cloud, a, b } = await two();
  a.put("save.srm", "one");
  await a.sync();
  await b.sync();
  a.put("save.srm", "two");
  await a.sync();
  for (let steps = 0; ; steps += 1) {
    b.data.disk.steps = steps;
    const answer = await b.sync();
    b.data.disk.steps = Infinity;
    if (b.text("save.srm") === "two") break;
    assert.equal(b.text("save.srm"), "one", `after ${steps} writes`);
    assert.notEqual(answer.kind, "synced");
    assert.ok(steps < 20);
  }
  assert.equal(cloud.files().size > 0 && a.text("save.srm"), "two");

  b.put("nostyra-slot1.state", new Uint8Array(6_000_000));
  cloud.disk.onStep = b.stop;
  assert.deepEqual(await b.sync(), { kind: "offline" });
  cloud.disk.onStep = () => undefined;
  assert.deepEqual(await b.sync(), { kind: "synced", changedHere: false }, "the module goes on");
  await a.sync();
  assert.equal(a.data.files().get(`${DIR}/nostyra-slot1.state`)?.length, 6_000_000);
});
