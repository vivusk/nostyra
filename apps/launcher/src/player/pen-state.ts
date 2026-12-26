// The pen of a game with a touch screen, between two frames. Import-free (node --test).

type Place = readonly [number, number];

const MOST = 0x7fff;

/** Place on a picture that lies at `box`, as the core counts: -0x7FFF to 0x7FFF. What is
 *  beside the picture counts as its edge. */
export function placeOnPicture(x: number, y: number, box: { left: number; top: number; width: number; height: number }): Place {
  const place = (at: number, start: number, size: number) =>
    size > 0 ? Math.round(Math.max(-1, Math.min(1, (2 * (at - start)) / size - 1)) * MOST) : 0;
  return [place(x, box.left, box.width), place(y, box.top, box.height)];
}

/** Many games look at the pen in every second frame. The same on phones (GamePen). */
const MIN_FRAMES = 2;

/** A tap may be over before the game has looked: it sees the pen for MIN_FRAMES frames all the same. */
export class PenState {
  private at: Place | null = null;
  private isLifted = false;
  private frames = 0;

  touch(at: Place): void {
    if (!this.at || this.isLifted) this.frames = 0;
    this.at = at;
    this.isLifted = false;
  }

  lift(): void {
    this.isLifted = true;
    if (this.frames >= MIN_FRAMES) this.at = null;
  }

  /** For the next frame; null: the pen is up. */
  next(): Place | null {
    const at = this.at;
    if (!at) return null;
    this.frames += 1;
    if (this.isLifted && this.frames >= MIN_FRAMES) this.at = null;
    return at;
  }
}
