// What the player page shows around the game: the picture's place, the toolbar that
// hides while nobody moves the mouse, and short notices.

import type { CoreOption } from "../backend/web/catalog/web-systems";
import type { PointerPlace } from "./core-module";
import { placeOnPicture } from "./pen-state";

const IDLE_MS = 2500;
const NOTICE_MS = 4000;

export type ToolbarAction = "pause" | "save" | "load" | "reset" | "mute" | "fullscreen";

function element<T extends HTMLElement>(selector: string): T {
  const found = document.querySelector<T>(selector);
  if (!found) throw new Error(`the player page has no ${selector}`);
  return found;
}

export class PlayerView {
  readonly canvas = element<HTMLCanvasElement>("#picture");
  private readonly notice = element("#notice");
  private readonly toolbar = element("#toolbar");
  private aspect = 4 / 3;
  private noticeTimer: ReturnType<typeof setTimeout> | undefined;
  private idleTimer: ReturnType<typeof setTimeout> | undefined;

  /** `onResize`: the picture's new size in pixels of the screen. */
  constructor(
    onAction: (action: ToolbarAction) => void,
    private readonly onResize: (width: number, height: number) => void,
  ) {
    this.toolbar.addEventListener("click", (event) => {
      const button = (event.target as Element).closest<HTMLButtonElement>("button[data-action]");
      if (!button) return;
      button.blur(); // else the next Enter or Space would press it again
      onAction(button.dataset.action as ToolbarAction);
    });
    window.addEventListener("resize", () => this.layOut());
    window.addEventListener("pointermove", () => this.wake());
    this.wake();
  }

  private wake(): void {
    document.body.classList.remove("idle");
    clearTimeout(this.idleTimer);
    this.idleTimer = setTimeout(() => document.body.classList.add("idle"), IDLE_MS);
  }

  setAspect(ratio: number): void {
    this.aspect = ratio;
    this.layOut();
  }

  /** The largest picture of the right shape that fits. */
  private layOut(): void {
    const height = Math.min(window.innerHeight, window.innerWidth / this.aspect);
    const width = height * this.aspect;
    Object.assign(this.canvas.style, { width: `${width}px`, height: `${height}px` });
    this.onResize(Math.round(width * devicePixelRatio), Math.round(height * devicePixelRatio));
  }

  /** The picture takes a finger, a pen or the mouse; one at a time. `onPen` gets null when it
   *  is lifted. Where the player aims, the mouse does not have to press. */
  enablePointer(kind: "touch" | "aim", onPen: (at: PointerPlace | null) => void): void {
    document.body.classList.add(kind === "aim" ? "aims" : "touch-screen");
    let held: number | null = null;
    const touch = (event: PointerEvent) =>
      onPen(placeOnPicture(event.clientX, event.clientY, this.canvas.getBoundingClientRect()));
    if (kind === "aim") {
      window.addEventListener("pointermove", (event) => {
        if (event.pointerType !== "mouse" || held !== null) return;
        touch(event);
        onPen(null); // the core keeps the place, and a stick can move it on
      });
    }
    this.canvas.addEventListener("pointerdown", (event) => {
      if (held !== null || event.button !== 0) return;
      held = event.pointerId;
      this.canvas.setPointerCapture(held); // goes on beside the picture
      touch(event);
    });
    this.canvas.addEventListener("pointermove", (event) => {
      if (event.pointerId === held) touch(event);
    });
    for (const end of ["pointerup", "pointercancel", "lostpointercapture"] as const) {
      this.canvas.addEventListener(end, (event) => {
        if (event.pointerId !== held) return;
        held = null;
        onPen(null);
      });
    }
  }

  /** A button that goes to the option's next value. */
  addOption({ label, values }: CoreOption, chosen: string | undefined, onChoose: (value: string) => void): void {
    let index = Math.max(0, values.findIndex(([value]) => value === chosen));
    const button = document.createElement("button");
    button.type = "button";
    const show = () => (button.textContent = `${label}: ${values[index][1]}`);
    button.addEventListener("click", () => {
      button.blur(); // else the next Enter or Space would press it again
      index = (index + 1) % values.length;
      show();
      onChoose(values[index][0]);
    });
    show();
    this.toolbar.append(button);
  }

  setPaused(paused: boolean): void {
    element('[data-action="pause"]').textContent = paused ? "Resume" : "Pause";
  }

  setMuted(muted: boolean): void {
    element('[data-action="mute"]').setAttribute("aria-pressed", String(muted));
  }

  show(text: string, milliseconds = NOTICE_MS): void {
    this.notice.textContent = text;
    this.notice.hidden = false;
    clearTimeout(this.noticeTimer);
    this.noticeTimer = setTimeout(() => (this.notice.hidden = true), milliseconds);
  }
}

/** Full screen for the whole launcher page: its Exit button and slot picker lie over the
 *  game and would not show if only this frame filled the screen. */
export async function toggleFullscreen(): Promise<void> {
  const page = window.parent.document;
  if (page.fullscreenElement) await page.exitFullscreen();
  else await page.documentElement.requestFullscreen();
}
