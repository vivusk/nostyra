// The buttons and sticks of every player, from the control ids that public/player-input.js
// and player-pads.js send (libretro joypad 0-15, stick halves 16-23, 27 = fast forward).
import type { PadInput } from "./core-module";

export const PLAYERS = 4;
export const FAST_FORWARD_ID = 27;
const FIRST_STICK_ID = 16;
const LAST_STICK_ID = 23;

export class PadState {
  private readonly buttons = new Array<number>(PLAYERS).fill(0);
  /** Per player: how far each half of an axis is pushed, in id order. */
  private readonly halves = Array.from({ length: PLAYERS }, () => new Array<number>(8).fill(0));

  /** Takes a control's new value; false if it is not one of a controller's. */
  set(player: number, id: number, value: number): boolean {
    if (player < 0 || player >= PLAYERS) return false;
    if (id >= 0 && id < FIRST_STICK_ID) {
      const bit = 1 << id;
      this.buttons[player] = value ? this.buttons[player] | bit : this.buttons[player] & ~bit;
      return true;
    }
    if (id < FIRST_STICK_ID || id > LAST_STICK_ID) return false;
    this.halves[player][id - FIRST_STICK_ID] = Math.max(0, Math.min(0x7fff, value));
    return true;
  }

  pad(player: number): PadInput {
    const [right, left, down, up, rightRight, rightLeft, rightDown, rightUp] = this.halves[player];
    return {
      buttons: this.buttons[player],
      sticks: [right - left, down - up, rightRight - rightLeft, rightDown - rightUp],
    };
  }
}
