// Draws the core's pictures on the player's canvas: first enlarged by a whole number
// without smoothing, then the browser fits the canvas to the screen, so that pixels stay
// sharp and still have the same size everywhere.
import type { CorePicture } from "./core-module";

/** Beyond this, more pixels cannot be seen. */
const MAX_SCALE = 8;

export class PicturePainter {
  private readonly target: OffscreenCanvasRenderingContext2D;
  private readonly source: OffscreenCanvasRenderingContext2D;
  private shown = { width: 0, height: 0 };

  constructor(private readonly canvas: OffscreenCanvas) {
    this.target = context(canvas, { alpha: false, desynchronized: true });
    this.source = context(new OffscreenCanvas(1, 1), { alpha: false });
  }

  /** The size on the screen. */
  resize(width: number, height: number): void {
    this.shown = { width, height };
    if (this.source.canvas.width > 1) this.enlarge();
  }

  paint(picture: CorePicture): void {
    const { width, height } = picture;
    if (width === 0 || height === 0) return;
    const { canvas } = this.source;
    if (canvas.width !== width || canvas.height !== height) Object.assign(canvas, { width, height });
    if ("pixels" in picture) this.source.putImageData(new ImageData(picture.pixels, width, height), 0, 0);
    else this.source.drawImage(picture, 0, 0);
    this.enlarge();
  }

  private enlarge(): void {
    const { canvas } = this.source;
    const scale = (shown: number, size: number) => Math.min(MAX_SCALE, Math.max(1, Math.ceil(shown / size)));
    const width = canvas.width * scale(this.shown.width, canvas.width);
    const height = canvas.height * scale(this.shown.height, canvas.height);
    if (this.canvas.width !== width || this.canvas.height !== height) Object.assign(this.canvas, { width, height });
    this.target.imageSmoothingEnabled = false; // a new size sets it back
    this.target.drawImage(canvas, 0, 0, width, height);
  }

  /** The last picture as a PNG in the game's own size. */
  async screenshot(): Promise<Uint8Array> {
    const blob = await this.source.canvas.convertToBlob({ type: "image/png" });
    return new Uint8Array(await blob.arrayBuffer());
  }
}

function context(canvas: OffscreenCanvas, options: CanvasRenderingContext2DSettings): OffscreenCanvasRenderingContext2D {
  const context = canvas.getContext("2d", options);
  if (!context) throw new Error("This browser cannot draw the game.");
  return context;
}
