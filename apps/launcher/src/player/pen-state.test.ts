// node --test: the pen between two frames, and its place on the picture.
import assert from "node:assert/strict";
import { test } from "node:test";
import { PenState, placeOnPicture } from "./pen-state.ts";

/** What the game sees in the next frames. */
const seen = (pen: PenState, frames: number) => Array.from({ length: frames }, () => pen.next());

test("a tap that is over before the game has looked is seen for two frames", () => {
  const pen = new PenState();
  assert.equal(pen.next(), null);
  pen.touch([1, 2]);
  pen.lift();
  assert.deepEqual(seen(pen, 4), [[1, 2], [1, 2], null, null]);
});

test("a tap that ends after one frame is seen for a second one", () => {
  const pen = new PenState();
  pen.touch([1, 2]);
  assert.deepEqual(pen.next(), [1, 2]);
  pen.lift();
  assert.deepEqual(seen(pen, 2), [[1, 2], null]);
});

test("the pen stays where it is held, and is up at once after that", () => {
  const pen = new PenState();
  pen.touch([1, 2]);
  assert.deepEqual(seen(pen, 2), [[1, 2], [1, 2]]);
  pen.touch([3, 4]);
  assert.deepEqual(pen.next(), [3, 4]);
  pen.lift();
  assert.equal(pen.next(), null);
});

test("every tap counts its own frames", () => {
  const pen = new PenState();
  pen.touch([1, 2]);
  assert.deepEqual(seen(pen, 3), [[1, 2], [1, 2], [1, 2]]);
  pen.lift();
  pen.touch([3, 4]);
  pen.lift();
  assert.deepEqual(seen(pen, 3), [[3, 4], [3, 4], null]);
  // The next one begins before the last one is over.
  pen.touch([5, 6]);
  pen.lift();
  assert.deepEqual(pen.next(), [5, 6]);
  pen.touch([7, 8]);
  pen.lift();
  assert.deepEqual(seen(pen, 3), [[7, 8], [7, 8], null]);
});

test("places run from edge to edge of the picture and stop there", () => {
  const box = { left: 100, top: 50, width: 256, height: 384 };
  assert.deepEqual(placeOnPicture(100, 50, box), [-0x7fff, -0x7fff]);
  assert.deepEqual(placeOnPicture(228, 242, box), [0, 0]);
  assert.deepEqual(placeOnPicture(356, 434, box), [0x7fff, 0x7fff]);
  assert.deepEqual(placeOnPicture(0, 9999, box), [-0x7fff, 0x7fff]);
  assert.deepEqual(placeOnPicture(5, 5, { left: 0, top: 0, width: 0, height: 0 }), [0, 0]);
});
