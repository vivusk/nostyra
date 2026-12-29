// node --test: what Settings and the chips show after a sync.
import assert from "node:assert/strict";
import { test } from "node:test";
import { CloudResults } from "./cloud-status.ts";

const conflict = { kind: "conflict", files: ["save.srm"], localTime: 1, remoteTime: 2, remoteDevice: "PC" } as const;

test("a conflict stays until the game is synced; copies of a game count each, as on the desktop", () => {
  const results = new CloudResults();
  results.recordGame([1, 2], conflict, 100);
  assert.deepEqual(results.view(), { lastSyncAt: 100, lastResult: "conflicts: 2", pendingUnits: 0, conflictGames: [1, 2] });
  assert.equal(results.chip(2)?.state, "conflict");
  results.recordPass({ isOffline: false, pending: 0, problem: null }, 200);
  assert.equal(results.view().lastResult, "conflicts: 2");
  results.recordGame([1, 2], { kind: "synced" }, 300);
  assert.deepEqual([results.view().lastResult, results.chip(1)], ["ok", null]);
});

test("offline keeps the time of the last sync, a problem is named", () => {
  const results = new CloudResults();
  results.recordGame([1], { kind: "synced" }, 100);
  results.recordPass({ isOffline: true, pending: 3, problem: null }, 200);
  assert.deepEqual(results.view(), { lastSyncAt: 100, lastResult: "offline", pendingUnits: 3, conflictGames: [] });
  results.recordGame([4], { kind: "skipped", reason: "too large" }, 300);
  assert.deepEqual(results.chip(4), { state: "error", error: "too large" });
  results.recordPass({ isOffline: false, pending: 1, problem: "too large" }, 400);
  assert.equal(results.view().lastResult, "too large");
  results.clear();
  assert.deepEqual([results.view().lastResult, results.chip(4)], [null, null]);
});
