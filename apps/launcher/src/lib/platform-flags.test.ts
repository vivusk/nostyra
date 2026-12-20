import assert from "node:assert/strict";
import { test } from "node:test";
import { gameActions, isMobile } from "./platform-flags.ts";

test("only Android and iOS use the mobile shell", () => {
  assert.equal(isMobile(), false);
  assert.equal(isMobile({}), false);
  assert.equal(isMobile({ android: false, ios: false }), false);
  assert.equal(isMobile({ android: true }), true);
  assert.equal(isMobile({ ios: true }), true);
});

test("game deletion and per-game settings stay hidden on mobile and while loading", () => {
  for (const setup of [undefined, { android: true }, { ios: true }]) {
    assert.deepEqual(gameActions("desktop", setup), { desktop: false, settings: false });
  }
  assert.deepEqual(gameActions("desktop", {}), { desktop: true, settings: true });
  assert.deepEqual(gameActions("web", {}), { desktop: false, settings: true });
});
