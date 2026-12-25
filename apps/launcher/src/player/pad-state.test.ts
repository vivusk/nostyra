// node --test: control ids to buttons and sticks.
import assert from "node:assert/strict";
import { test } from "node:test";
import { FAST_FORWARD_ID, PadState } from "./pad-state.ts";

test("buttons are bits, stick halves make axes", () => {
  const pads = new PadState();
  assert.ok(pads.set(0, 0, 1) && pads.set(0, 8, 1) && pads.set(0, 15, 1));
  assert.ok(pads.set(0, 0, 0));
  assert.equal(pads.pad(0).buttons, (1 << 8) | (1 << 15));
  pads.set(1, 17, 0x7fff);
  pads.set(1, 18, 100);
  pads.set(1, 20, 0x8123);
  pads.set(1, 23, 5);
  assert.deepEqual(pads.pad(1), { buttons: 0, sticks: [-0x7fff, 100, 0x7fff, -5] });
  assert.deepEqual(pads.pad(2), { buttons: 0, sticks: [0, 0, 0, 0] });
});

test("other controls and players are not taken", () => {
  const pads = new PadState();
  assert.equal(pads.set(0, FAST_FORWARD_ID, 1), false);
  assert.equal(pads.set(4, 0, 1), false);
  assert.equal(pads.pad(0).buttons, 0);
});
