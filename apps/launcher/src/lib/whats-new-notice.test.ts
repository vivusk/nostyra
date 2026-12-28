// node --test: the notice on Home stays closed for its version only, with or without storage.
import assert from "node:assert/strict";
import { test } from "node:test";
import { closeNotice, isNoticeClosed } from "./whats-new-notice.ts";

function withStorage(storage: unknown, run: () => void) {
  const before = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  Object.defineProperty(globalThis, "localStorage", { value: storage, configurable: true });
  try {
    run();
  } finally {
    if (before) Object.defineProperty(globalThis, "localStorage", before);
    else delete (globalThis as { localStorage?: unknown }).localStorage;
  }
}

test("closing is stored, and the next version shows again", () => {
  const values = new Map<string, string>();
  const storage = { getItem: (key: string) => values.get(key) ?? null, setItem: (key: string, value: string) => void values.set(key, value) };
  withStorage(storage, () => {
    assert.equal(isNoticeClosed("1.0.0"), false);
    closeNotice("1.0.0");
    assert.equal(isNoticeClosed("1.0.0"), true);
    assert.deepEqual([...values.values()], ["1.0.0"]);
    assert.equal(isNoticeClosed("1.1.0"), false);
  });
});

test("blocked storage: closed until the app starts again", () => {
  const blocked = () => {
    throw new Error("blocked");
  };
  withStorage({ getItem: blocked, setItem: blocked }, () => {
    assert.equal(isNoticeClosed("2.0.0"), false);
    closeNotice("2.0.0");
    assert.equal(isNoticeClosed("2.0.0"), true);
  });
});
