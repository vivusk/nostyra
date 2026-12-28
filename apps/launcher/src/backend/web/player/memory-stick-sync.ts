// The memory stick of one web play session: what the core has complete goes to the save
// folder as soon as it changes (memory-stick-store.ts). What is still not there at the end is
// parked as one journal (pending-saves.ts), and nothing is lost without a word.
import type { SessionEndedEvent } from "../../../api/tauri-events";
import type { KeptFile } from "../../../player/core-module";
import type { DataDir } from "../fs/data-dir";
import { commandError } from "../web-command-table";
import { crc32Update } from "./crc32-stream";
import { stickRule } from "./memory-stick-rule";
import { MemoryStickStore } from "./memory-stick-store";
import { parkPendingSave, pendingSave, removePendingSave } from "./pending-saves";
import { WriteQueue } from "./write-queue";

type SessionError = NonNullable<SessionEndedEvent["error"]>;

export interface OpenedStick {
  store: MemoryStickStore;
  files: KeptFile[];
  notice: string | null;
}

/** Before the game starts: ends what the last session could not. */
export async function openStick(data: DataDir, dir: string): Promise<OpenedStick> {
  const store = new MemoryStickStore(data, dir, await stickRule());
  try {
    const parked = await pendingSave(store.journalPath);
    const { files, asides } = await store.open(parked);
    if (parked) await removePendingSave(store.journalPath);
    const notice = `The files of the last in-game save have changed since. It was not written over them, but kept as ${asides.join(" and ")} in the save folder.`;
    return { store, files, notice: asides.length > 0 ? notice : null };
  } catch (error) {
    throw commandError("storage", `The in-game saves are not ready. ${error instanceof Error ? error.message : String(error)}`);
  }
}

export class StickSync {
  /** Not in the folder yet. */
  private latest: KeptFile[] | null = null;
  /** What the core has. */
  private files: KeptFile[] = [];
  private readonly queue = new WriteQueue(() => this.writeLatest());
  private readonly told = new Set<string>();

  constructor(
    private readonly store: MemoryStickStore,
    private readonly tell: (text: string) => void,
  ) {}

  /** The core has these files at the start. */
  startFrom(files: KeptFile[]): void {
    this.files = files;
    this.store.startFrom(files);
  }

  /** All files that the core has now. */
  accept(files: KeptFile[]): void {
    this.files = this.latest = files;
    const other = files.find(({ path }) => !this.store.keeps(path));
    if (other) this.tellOnce("other", `The game has written ${other.path}. The browser keeps only saves, not this file.`);
    void this.queue.push();
  }

  /** CRC of one file as the core has it now; null: it has none. */
  crcOf(path: string | null | undefined): number | null {
    const file = this.files.find((file) => file.path === path);
    return file ? crc32Update(0, file.bytes) : null;
  }

  /** Tries again what has failed. */
  flush(): void {
    if (this.latest || this.store.isUnfinished) void this.queue.push();
  }

  private tellOnce(what: string, text: string): void {
    if (!this.told.has(what)) this.tell(text);
    this.told.add(what);
  }

  private async writeLatest(): Promise<void> {
    const files = this.latest;
    if (files) await this.store.write(files);
    else await this.store.settle();
    if (this.latest === files) this.latest = null;
    if (this.store.aside) this.tellOnce("aside", `Something else has changed the saves of this game. Yours are kept as ${this.store.aside}.`);
  }

  /** Last write at the end of the session. Paths of what is parked for a later retry and of
   *  what could not even be parked, and what else the player has to know. */
  async finish(): Promise<{ parked: string[]; lost: string[]; error: SessionError | null }> {
    await this.queue.end();
    const rest = this.latest && this.store.unwritten(this.latest);
    if (rest) {
      try {
        await parkPendingSave(this.store.journalPath, rest.journal);
        return { parked: [this.store.journalPath], lost: [], error: null };
      } catch (error) {
        console.error(`${this.store.journalPath} could not be parked`, error);
        return { parked: [], lost: rest.saves, error: null };
      }
    }
    return { parked: [], lost: [], error: this.problem() };
  }

  private problem(): SessionError | null {
    if (this.store.isUnfinished) {
      return {
        kind: "core",
        message: "Your last in-game save is not finished",
        detail: "It is complete in the save folder, but some of its files could not be replaced. If the browser is out of storage, delete save states you do not need. Then start the game here again to finish the save, before you play it anywhere else.",
      };
    }
    if (!this.store.aside) return null;
    return {
      kind: "core",
      message: "Your in-game saves were kept apart",
      detail: `The saves of this game were changed by another app or browser while you played. Nothing was written over them. Yours are in the save folder as ${this.store.aside}.`,
    };
  }
}
