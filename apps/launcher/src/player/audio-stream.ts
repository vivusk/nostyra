// The sound between the game and the loudspeaker: a queue that is read at the speaker's
// rate. The two clocks never agree exactly, so the reading speed bends by a tiny,
// inaudible amount to keep the queue at the wanted length. Pure (node --test); the
// audio thread runs it (audio-worklet.ts).

/** Wanted length: enough for a few frames that come late. */
const TARGET_SECONDS = 0.06;
/** Beyond this the game ran ahead (a slow start, a pause): drop to the target. */
const MAX_SECONDS = 0.25;
const MAX_BEND = 0.01;
/** Weight of the newest reading in the average length (frames come in lumps). */
const SMOOTHING = 0.02;
/** What is left of the last sample after each one while there is nothing to play. */
const FADE = 0.995;

export class AudioStream {
  private readonly gameRate: number;
  private readonly speakerRate: number;
  private readonly target: number;
  private readonly left: Float32Array;
  private readonly right: Float32Array;
  private readonly size: number;
  /** Counted from the start of the stream, in samples of the game. */
  private written = 0;
  private position = 0;
  private average: number;
  private playing = false;
  private lastLeft = 0;
  private lastRight = 0;

  constructor(gameRate: number, speakerRate: number) {
    this.gameRate = gameRate;
    this.speakerRate = speakerRate;
    this.target = gameRate * TARGET_SECONDS;
    this.size = Math.ceil(gameRate);
    this.left = new Float32Array(this.size);
    this.right = new Float32Array(this.size);
    this.average = this.target;
  }

  /** Samples waiting. */
  get queued(): number {
    return this.written - this.position;
  }

  /** Adds interleaved stereo samples. */
  push(samples: Int16Array): void {
    for (let i = 0; i + 1 < samples.length; i += 2) {
      const at = this.written % this.size;
      this.left[at] = samples[i] / 0x8000;
      this.right[at] = samples[i + 1] / 0x8000;
      this.written += 1;
    }
    if (this.queued > this.gameRate * MAX_SECONDS) {
      this.position = this.written - this.target;
      this.average = this.target;
    }
  }

  /** Fills one block for the speaker. */
  read(left: Float32Array, right: Float32Array): void {
    if (!this.playing && this.queued >= this.target) {
      this.playing = true;
      this.average = this.queued;
    }
    this.average += (this.queued - this.average) * SMOOTHING;
    const error = (this.average - this.target) / this.target;
    const bend = Math.max(-MAX_BEND, Math.min(MAX_BEND, error * MAX_BEND));
    const step = (this.gameRate / this.speakerRate) * (1 + bend);
    for (let i = 0; i < left.length; i++) {
      // The curve through four samples needs two ahead.
      if (this.playing && this.queued < 3) this.playing = false;
      if (this.playing) {
        this.lastLeft = this.sample(this.left);
        this.lastRight = this.sample(this.right);
        this.position += step;
      } else {
        this.lastLeft *= FADE;
        this.lastRight *= FADE;
      }
      left[i] = this.lastLeft;
      right[i] = this.lastRight;
    }
  }

  /** The value at `position`, on a smooth curve through the samples around it. */
  private sample(channel: Float32Array): number {
    const whole = Math.floor(this.position);
    const t = this.position - whole;
    const a = channel[(whole - 1 + this.size) % this.size];
    const b = channel[whole % this.size];
    const c = channel[(whole + 1) % this.size];
    const d = channel[(whole + 2) % this.size];
    const slope = (c - a) / 2;
    const curve = a - 2.5 * b + 2 * c - 0.5 * d;
    const bow = (d - a) / 2 + 1.5 * (b - c);
    return b + t * (slope + t * (curve + t * bow));
  }
}
