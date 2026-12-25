// node --test: how many frames run on screens of different rates.
import assert from "node:assert/strict";
import { test } from "node:test";
import { FramePacer } from "./frame-pacer.ts";

/** Frames due at each refresh of a screen with `hz`, after the warm-up. */
function run(hz: number, fps: number, seconds: number): number[] {
  const pacer = new FramePacer();
  const due: number[] = [];
  for (let n = 0; n < hz * seconds; n++) due.push(pacer.framesDue((n * 1000) / hz, fps));
  return due.slice(hz);
}

const sum = (values: number[]) => values.reduce((a, b) => a + b, 0);

test("a screen close to the game's rate shows every frame once", () => {
  for (const fps of [60.0988, 59.9227, 59.7275]) assert.ok(run(60, fps, 10).every((due) => due === 1), String(fps));
});

test("screens with a multiple of the rate show each frame equally long", () => {
  const every = (list: number[], n: number) => list.every((due, i) => due + list.slice(i + 1, i + n).reduce((a, b) => a + b, 0) === 1 || i > list.length - n);
  assert.ok(every(run(120, 60.0988, 10), 2));
  assert.ok(every(run(180, 60.0988, 10), 3));
  assert.ok(every(run(240, 59.7275, 10), 4));
});

test("other rates follow real time", () => {
  for (const [hz, fps] of [[60, 50], [144, 60.0988], [75, 60.0988], [60, 75]]) {
    const frames = sum(run(hz, fps, 21));
    assert.ok(Math.abs(frames - fps * 20) <= 2, `${hz} Hz, ${fps} fps: ${frames}`);
  }
});

test("a missed refresh is caught up, a long gap is not", () => {
  const pacer = new FramePacer();
  let now = 0;
  const next = (passed: number) => pacer.framesDue((now += passed), 60.0988);
  for (let n = 0; n < 100; n++) next(1000 / 60);
  assert.equal(next(2000 / 60), 2);
  assert.equal(next(1000 / 60), 1);
  assert.equal(next(5000), 1);
  assert.equal(next(1000 / 60), 1);
  pacer.restart();
  assert.equal(next(90), 1);
});
