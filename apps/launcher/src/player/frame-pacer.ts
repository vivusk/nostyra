// When to run a frame: a pure clock over the browser's animation frames. A screen whose
// rate is close to the game's (or to twice, three or four times as much) sets the pace,
// one picture per one, two, ... refreshes, so that no picture is shown twice or left out;
// the sound follows (audio-stream.ts). On other screens real time decides.

/** How far the game's speed may be bent to the screen's. */
const MAX_BEND = 0.0075;
const MAX_REFRESHES = 4;
/** Frames to catch up at most; a longer gap was a pause (hidden tab, debugger). */
const MAX_FRAMES = 4;
/** Weight of the newest interval in the measured refresh time. */
const SMOOTHING = 0.05;
/** Refreshes measured before the screen may set the pace. */
const WARM_UP = 30;

export class FramePacer {
  private last: number | null = null;
  private interval = 0;
  private measured = 0;
  /** Frames owed: whole ones are due. */
  private owed = 0;

  /** After a pause: the time that passed does not count. */
  restart(): void {
    this.last = null;
    this.owed = 0;
  }

  /** How many frames to run at the animation frame `now` (ms) for a game of `fps`. */
  framesDue(now: number, fps: number): number {
    if (this.last === null) {
      this.last = now;
      return 1;
    }
    const passed = now - this.last;
    this.last = now;
    if (passed * fps > MAX_FRAMES * 1000) {
      this.owed = 0;
      return 1;
    }
    this.measure(passed);
    const refreshes = this.refreshesPerFrame(fps);
    if (refreshes === null) this.owed += (passed * fps) / 1000;
    else this.owed += Math.round(passed / this.interval) / refreshes;
    // Thirds do not add up to exactly one.
    const due = Math.floor(this.owed + 1e-6);
    this.owed = Math.max(0, this.owed - due);
    return due;
  }

  private measure(passed: number): void {
    // A missed refresh says nothing about the screen.
    if (this.measured > 0 && passed > this.interval * 1.5) return;
    this.interval += (passed - this.interval) * Math.max(SMOOTHING, 1 / (this.measured + 1));
    this.measured += 1;
  }

  /** Screen refreshes per game frame, if they go together. */
  private refreshesPerFrame(fps: number): number | null {
    if (this.measured < WARM_UP) return null;
    const refreshes = 1000 / fps / this.interval;
    const whole = Math.round(refreshes);
    const fits = whole >= 1 && whole <= MAX_REFRESHES && Math.abs(refreshes / whole - 1) <= MAX_BEND;
    return fits ? whole : null;
  }
}
