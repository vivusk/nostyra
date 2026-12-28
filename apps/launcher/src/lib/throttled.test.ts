import assert from "node:assert/strict";
import { test } from "node:test";
import { throttled } from "./throttled.ts";

test("calls in a burst do the work once, later calls again", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let done = 0;
  const refresh = throttled(500, () => done++);
  refresh.run();
  refresh.run();
  assert.equal(done, 0);
  t.mock.timers.tick(500);
  assert.equal(done, 1);
  refresh.run();
  t.mock.timers.tick(500);
  assert.equal(done, 2);
  refresh.run();
  refresh.cancel();
  t.mock.timers.tick(500);
  assert.equal(done, 2);
});
