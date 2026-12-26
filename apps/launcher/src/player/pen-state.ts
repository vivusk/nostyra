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

/** A tap may begin and end between two frames: the game sees it for one frame all the same. */
export class PenState {
  private at: Place | null = null;
  private isDown = false;

  touch(at: Place): void {
    this.at = at;
    this.isDown = true;
  }

  lift(): void {
    this.isDown = false;
  }

  /** For the next frame. */
  next(): Place | null {
    const at = this.at;
    if (!this.isDown) this.at = null;
    return at;
  }
}
