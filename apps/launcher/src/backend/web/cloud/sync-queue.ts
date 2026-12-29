// One sync request at a time, in the order they came; what a waiting player needs goes first
// and stops what is running. Knows nothing of browsers, so it runs under `node --test`.
import type { FromWorker, SyncAnswer, SyncFolders, SyncRequest, ToWorker } from "./cloud-messages.ts";

/** The worker, as far as the queue is concerned. */
export interface SyncWorker {
  postMessage(message: ToWorker): void;
  onmessage: ((event: MessageEvent<FromWorker>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
}

/** `stopped`: made way for something more urgent and did nothing, or not all of it. */
export type QueueAnswer = SyncAnswer | { kind: "stopped" };

interface Job {
  id: number;
  request: SyncRequest;
  folders: SyncFolders;
  isUrgent: boolean;
  isStopped: boolean;
  resolve: (answer: QueueAnswer) => void;
}

export class SyncQueue {
  private worker: SyncWorker | null = null;
  private readonly waiting: Job[] = [];
  private running: Job | null = null;
  private nextId = 1;

  private readonly startWorker: () => SyncWorker;

  constructor(startWorker: () => SyncWorker) {
    this.startWorker = startWorker;
  }

  get isBusy(): boolean {
    return this.running !== null || this.waiting.length > 0;
  }

  run(request: SyncRequest, folders: SyncFolders): Promise<QueueAnswer> {
    return new Promise((resolve) => this.add({ id: this.nextId++, request, folders, isUrgent: false, isStopped: false, resolve }));
  }

  /** For a player who waits: `offline` after `budgetMs`, except while files are being put in
   *  their places, which takes a moment and must not overlap with the game. */
  runUrgent(request: SyncRequest, folders: SyncFolders, budgetMs: number): Promise<SyncAnswer> {
    return new Promise((resolve) => {
      const job: Job = {
        id: this.nextId++,
        request,
        folders,
        isUrgent: true,
        isStopped: false,
        resolve: (answer) => {
          clearTimeout(timer);
          resolve(answer.kind === "stopped" ? { kind: "offline" } : answer);
        },
      };
      const timer = setTimeout(() => this.giveUp(job), budgetMs);
      this.add(job);
    });
  }

  /** Stops what is running and waits until it is out of the way. */
  async clear(): Promise<void> {
    const job = this.running;
    if (!job) return;
    const { resolve } = job;
    await new Promise<void>((done) => {
      job.resolve = (answer) => {
        resolve(answer);
        done();
      };
      this.stop(job);
    });
  }

  private add(job: Job): void {
    if (job.isUrgent) {
      const place = this.waiting.findIndex((other) => !other.isUrgent);
      this.waiting.splice(place < 0 ? this.waiting.length : place, 0, job);
      if (this.running && !this.running.isUrgent) this.stop(this.running);
    } else this.waiting.push(job);
    this.next();
  }

  private next(): void {
    if (this.running) return;
    const job = this.waiting.shift();
    if (!job) return;
    this.running = job;
    this.worker ??= this.connect();
    this.worker.postMessage({ kind: "run", id: job.id, request: job.request, folders: job.folders });
  }

  private stop(job: Job): void {
    if (job.isStopped) return;
    job.isStopped = true;
    this.worker?.postMessage({ kind: "stop" });
  }

  private giveUp(job: Job): void {
    const place = this.waiting.indexOf(job);
    if (place >= 0) {
      this.waiting.splice(place, 1);
      job.resolve({ kind: "stopped" });
    } else if (job === this.running) this.stop(job);
  }

  private finish(answer: QueueAnswer): void {
    const job = this.running;
    this.running = null;
    job?.resolve(answer);
    this.next();
  }

  private connect(): SyncWorker {
    const worker = this.startWorker();
    worker.onmessage = ({ data }) => {
      const job = this.running;
      if ("applying" in data) {
        // Nothing here has been touched and nothing will be: the player need not wait for a
        // slow folder to let go.
        if (job?.isStopped && !data.applying) job.resolve({ kind: "stopped" });
        return;
      }
      if (data.id !== job?.id) return;
      // It may have got to its end before it noticed.
      const didStop = job.isStopped && data.answer.kind === "offline";
      this.finish(didStop ? { kind: "stopped" } : data.answer);
    };
    worker.onerror = (event) => {
      console.error("cloud saves: the worker failed", event.message);
      this.worker = null; // the next request starts another
      this.finish({ kind: "skipped", reason: "the sync could not start" });
    };
    return worker;
  }
}
