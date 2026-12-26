// Writes of a play session to the Data folder, one after the other. One that fails (a busy
// file, phase 00 D13) is tried again after 1 s and 5 s, then when there is something new.

const RETRY_DELAYS_MS = [1_000, 5_000];

export class WriteQueue {
  private queue: Promise<void> = Promise.resolve();
  private retries = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private isEnding = false;

  /** `write` writes everything that is not written yet. */
  constructor(private readonly write: () => Promise<void>) {}

  /** There may be something new. */
  push(): Promise<void> {
    this.retries = 0;
    return this.run();
  }

  /** The last time: resolves when it is done or has failed. */
  end(): Promise<void> {
    this.isEnding = true;
    this.stopRetrying();
    return this.run();
  }

  stopRetrying(): void {
    clearTimeout(this.timer);
  }

  private run(): Promise<void> {
    this.queue = this.queue.then(() => this.write().catch((error) => this.onError(error)));
    return this.queue;
  }

  private onError(error: unknown): void {
    console.warn("in-game save not written to the Data folder; kept in memory", error);
    const delay = RETRY_DELAYS_MS[this.retries];
    if (delay === undefined || this.isEnding) return;
    this.retries += 1;
    this.stopRetrying();
    this.timer = setTimeout(() => void this.run(), delay);
  }
}
