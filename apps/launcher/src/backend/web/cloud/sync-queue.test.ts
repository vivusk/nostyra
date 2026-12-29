// node --test: who goes first, and who has to wait for whom.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { FromWorker, SyncAnswer, SyncFolders, SyncRequest, ToWorker } from "./cloud-messages.ts";
import { SyncQueue, type SyncWorker } from "./sync-queue.ts";

const folders = {} as SyncFolders;
const request = (accountId: string) => ({ kind: "changed", session: { accountId }, units: [] }) as unknown as SyncRequest;
const synced: SyncAnswer = { kind: "synced", changedHere: false };

function setUp() {
  const asked: string[] = [];
  const worker: SyncWorker & { id: number; stops: number; say: (message: FromWorker) => void; end: (answer: SyncAnswer) => void } = {
    id: 0,
    stops: 0,
    onmessage: null,
    onerror: null,
    postMessage(message: ToWorker) {
      if (message.kind === "stop") this.stops += 1;
      else {
        this.id = message.id;
        asked.push((message.request as unknown as { session: { accountId: string } }).session.accountId);
      }
    },
    say(message) {
      this.onmessage?.({ data: message } as MessageEvent<FromWorker>);
    },
    end(answer) {
      this.say({ id: this.id, answer });
    },
  };
  let started = 0;
  const queue = new SyncQueue(() => {
    started += 1;
    return worker;
  });
  return { asked, worker, queue, started: () => started };
}

test("one at a time, in order", async () => {
  const { asked, worker, queue } = setUp();
  const [a, b] = [queue.run(request("a"), folders), queue.run(request("b"), folders)];
  assert.deepEqual(asked, ["a"]);
  worker.end(synced);
  assert.deepEqual(await a, synced);
  assert.deepEqual(asked, ["a", "b"]);
  worker.end({ kind: "offline" });
  assert.deepEqual(await b, { kind: "offline" });
  assert.equal(queue.isBusy, false);
});

test("a waiting player stops what runs and goes before what waits", async () => {
  const { asked, worker, queue } = setUp();
  const running = queue.run(request("a"), folders);
  void queue.run(request("b"), folders);
  const urgent = queue.runUrgent(request("play"), folders, 1000);
  assert.equal(worker.stops, 1);
  worker.say({ applying: false });
  assert.deepEqual(await running, { kind: "stopped" });
  assert.deepEqual(asked, ["a"], "the worker still has to come to its end");
  worker.end({ kind: "offline" });
  assert.deepEqual(asked, ["a", "play"]);
  worker.end(synced);
  assert.deepEqual(await urgent, synced);
});

test("what got to its end in spite of the stop counts", async () => {
  const { worker, queue } = setUp();
  const running = queue.run(request("a"), folders);
  void queue.runUrgent(request("play"), folders, 1000);
  worker.say({ applying: true });
  worker.end(synced);
  assert.deepEqual(await running, synced);
  worker.end(synced);
});

test("a player waits no longer than agreed, but for files being put in place", async () => {
  const { worker, queue } = setUp();
  const slow = queue.runUrgent(request("play"), folders, 5);
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(worker.stops, 1);
  worker.say({ applying: false });
  assert.deepEqual(await slow, { kind: "offline" });
  worker.end({ kind: "offline" });

  const applying = queue.runUrgent(request("play"), folders, 5);
  await new Promise((resolve) => setTimeout(resolve, 20));
  worker.say({ applying: true });
  worker.end(synced);
  assert.deepEqual(await applying, synced);
});

test("clearing waits until nothing is written any more", async () => {
  const { worker, queue } = setUp();
  await queue.clear();
  const running = queue.run(request("a"), folders);
  let isClear = false;
  const cleared = queue.clear().then(() => (isClear = true));
  worker.say({ applying: true });
  await Promise.resolve();
  assert.equal(isClear, false);
  worker.end(synced);
  await cleared;
  assert.deepEqual(await running, synced);
});

test("a worker that fails is replaced", async () => {
  const { worker, queue, started } = setUp();
  const [first, second] = [queue.run(request("a"), folders), queue.run(request("b"), folders)];
  const warn = console.error;
  console.error = () => undefined;
  worker.onerror?.({ message: "no such file" } as ErrorEvent);
  console.error = warn;
  assert.equal((await first).kind, "skipped");
  worker.end(synced);
  assert.deepEqual(await second, synced);
  assert.equal(started(), 2);
});
