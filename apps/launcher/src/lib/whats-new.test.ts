// node --test: which changes an edition shows, and that the texts belong to this version.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { appEdition, changesFor, OWN_CORES_ENTRY, shortList, type AppEdition } from "./whats-new.ts";
import { RELEASE_NEWS } from "./whats-new-entries.ts";

const EDITIONS: AppEdition[] = ["desktop", "android", "ios", "web"];

test("the texts are those of the version that ships them", () => {
  const { version } = JSON.parse(readFileSync(new URL("../../package.json", import.meta.url), "utf8")) as { version: string };
  assert.equal(RELEASE_NEWS.version, version, "new version: rewrite src/lib/whats-new-entries.ts");
  assert.notEqual(RELEASE_NEWS.since, version);
});

test("every edition has changes, each with a name of its own and something to read", () => {
  const ids = RELEASE_NEWS.changes.map(({ id }) => id);
  assert.equal(new Set(ids).size, ids.length);
  for (const edition of EDITIONS) {
    const shown = changesFor(RELEASE_NEWS, edition);
    assert.ok(shown.length > 0, edition);
    for (const change of shown) assert.ok(change.details.length > 0, `${change.id} on ${edition}`);
  }
});

test("the (i) beside a Nostyra core has an entry to open in every edition", () => {
  for (const edition of EDITIONS) {
    assert.ok(changesFor(RELEASE_NEWS, edition).some(({ id }) => id === OWN_CORES_ENTRY), `${edition}: keep the entry or point the (i) in core-picker.tsx elsewhere`);
  }
});

test("changes and paragraphs of other editions are left out", () => {
  const change = { kind: "new" as const, title: "T", summary: "S" };
  const news = {
    version: "2",
    since: "1",
    changes: [
      { ...change, id: "all", details: ["for all", { text: "for phones", only: ["android", "ios"] as AppEdition[] }] },
      { ...change, id: "web", only: ["web"] as AppEdition[], details: ["for the web"] },
    ],
  };
  assert.deepEqual(changesFor(news, "web").map(({ id }) => id), ["all", "web"]);
  assert.deepEqual(changesFor(news, "desktop"), [{ ...change, id: "all", details: ["for all"] }]);
  assert.deepEqual(changesFor(news, "ios")[0].details, ["for all", "for phones"]);
});

test("the line on Home names the first changes and counts the rest", () => {
  const changes = ["A", "B", "C", "D", "E"].map((title) => ({ title }));
  assert.equal(shortList(changes), "A · B · C · and 2 more");
  assert.equal(shortList(changes.slice(0, 3)), "A · B · C");
});

test("phones are told apart from the desktop app", () => {
  assert.equal(appEdition("web", {}), "web");
  assert.equal(appEdition("desktop", { android: true }), "android");
  assert.equal(appEdition("desktop", { ios: true }), "ios");
  assert.equal(appEdition("desktop", undefined), "desktop");
});
