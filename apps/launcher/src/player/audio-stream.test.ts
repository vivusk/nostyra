// node --test: the sound queue against clocks that disagree.
import assert from "node:assert/strict";
import { test } from "node:test";
import { AudioStream } from "./audio-stream.ts";

const BLOCK = 128;

/** Plays a sine wave through the stream; the game is `drift` times as fast as it says. */
function play(gameRate: number, speakerRate: number, drift: number, seconds: number) {
  const stream = new AudioStream(gameRate, speakerRate);
  const tone = (n: number) => Math.round(Math.sin((n * 2 * Math.PI * 440) / gameRate) * 0x4000);
  const heard: number[] = [];
  const queued: number[] = [];
  let sent = 0;
  let owed = 0;
  for (let block = 0; block * BLOCK < seconds * speakerRate; block++) {
    // One frame of the game about every sixth block.
    owed += (BLOCK / speakerRate) * 60 * drift;
    while (owed >= 1) {
      owed -= 1;
      const count = Math.floor(gameRate / 60);
      const samples = new Int16Array(count * 2);
      for (let i = 0; i < count; i++) samples.fill(tone(sent + i), i * 2, i * 2 + 2);
      sent += count;
      stream.push(samples);
    }
    const [left, right] = [new Float32Array(BLOCK), new Float32Array(BLOCK)];
    stream.read(left, right);
    assert.deepEqual(left, right);
    heard.push(...left);
    queued.push(stream.queued / gameRate);
  }
  return { heard, queued };
}

test("no gaps and no growing delay, whichever clock is faster", () => {
  for (const [gameRate, speakerRate] of [[32040, 48000], [48000, 44100], [44100, 48000]]) {
    for (const drift of [1, 1.004, 0.996]) {
      const { heard, queued } = play(gameRate, speakerRate, drift, 20);
      const settled = queued.slice(queued.length / 4);
      const label = `${gameRate} to ${speakerRate}, ${drift}`;
      assert.ok(Math.min(...settled) > 0.01, `${label}: ran dry`);
      assert.ok(Math.max(...settled) < 0.12, `${label}: delay`);
      // A sine wave of this height never jumps further than this from sample to sample.
      const steepest = (0.5 * 2 * Math.PI * 440) / speakerRate;
      const tail = heard.slice(heard.length / 4);
      const jump = tail.reduce((most, value, i) => (i ? Math.max(most, Math.abs(value - tail[i - 1])) : 0), 0);
      assert.ok(jump < steepest * 1.1, `${label}: click of ${jump}`);
    }
  }
});

test("without samples the sound fades out, and it starts again with a full queue", () => {
  const stream = new AudioStream(48000, 48000);
  const [left, right] = [new Float32Array(BLOCK), new Float32Array(BLOCK)];
  stream.push(new Int16Array(2 * 3000).fill(0x4000));
  for (let n = 0; n < 100; n++) stream.read(left, right);
  assert.ok(Math.abs(left[BLOCK - 1]) < 0.001);
  stream.push(new Int16Array(2 * 100).fill(0x4000));
  stream.read(left, right);
  assert.ok(Math.abs(left[BLOCK - 1]) < 0.001, "a few samples are not enough");
  stream.push(new Int16Array(2 * 3000).fill(0x4000));
  stream.read(left, right);
  assert.equal(left[BLOCK - 1], 0.5);
});

test("a game that ran ahead does not leave a delay behind", () => {
  const stream = new AudioStream(48000, 48000);
  stream.push(new Int16Array(2 * 40000));
  assert.ok(stream.queued <= 48000 * 0.07);
});
