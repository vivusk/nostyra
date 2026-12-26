// node --test: the pen between two frames, and its place on the picture.
import assert from "node:assert/strict";
import { test } from "node:test";
import { PenState, placeOnPicture } from "./pen-state.ts";

test("a tap between two frames is seen once", () => {
  const pen = new PenState();
  assert.equal(pen.next(), null);
  pen.touch([1, 2]);
  pen.lift();
  assert.deepEqual(pen.next(), [1, 2]);
  assert.equal(pen.next(), null);
});

test("the pen stays where it is held", () => {
  const pen = new PenState();
  pen.touch([1, 2]);
  assert.deepEqual(pen.next(), [1, 2]);
  assert.deepEqual(pen.next(), [1, 2]);
  pen.touch([3, 4]);
  assert.deepEqual(pen.next(), [3, 4]);
  pen.lift();
  assert.deepEqual(pen.next(), [3, 4]);
  assert.equal(pen.next(), null);
});

test("places run from edge to edge of the picture and stop there", () => {
  const box = { left: 100, top: 50, width: 256, height: 384 };
  assert.deepEqual(placeOnPicture(100, 50, box), [-0x7fff, -0x7fff]);
  assert.deepEqual(placeOnPicture(228, 242, box), [0, 0]);
  assert.deepEqual(placeOnPicture(356, 434, box), [0x7fff, 0x7fff]);
  assert.deepEqual(placeOnPicture(0, 9999, box), [-0x7fff, 0x7fff]);
  assert.deepEqual(placeOnPicture(5, 5, { left: 0, top: 0, width: 0, height: 0 }), [0, 0]);
});
