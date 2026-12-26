// SRAM write-back of one web play session: the player sends the core's SRAM (and
// clock, and memory cards) whenever it saves them — on our 30 s / tab-hidden flush, in its
// own menu, and at exit — and only bytes whose CRC changed are written, atomically,
// to the game's save folder (`sram-rule.ts` picks save.srm or save.web.srm). A busy
// file (phase 00 D13) is retried after 1 s and 5 s, then at the next flush; bytes
// still unwritten when the session ends are parked (pending-saves.ts); what cannot be
// parked either (the browser's storage is full) is reported as lost.
import type { DataDir } from "../fs/data-dir";
import { crc32Update } from "./crc32-stream";
import type { DataFileNames } from "./game-data-paths";
import { parkPendingSave, removePendingSave } from "./pending-saves";
import { sramInFile, sramToWrite, type SramFolderFacts } from "./sram-rule";

const RETRY_DELAYS_MS = [1_000, 5_000];

type Fixed = "sram" | "rtc" | "saveFile";
/** One of these, or the file name of a memory card that is named after its game. */
type Kind = string;

export type SaveBytes = Record<Fixed, Uint8Array | null> & { cards: Record<string, Uint8Array> };
type ByKind = Record<Kind, Uint8Array | null>;

const crcOf = (bytes: Uint8Array | null) => (bytes ? crc32Update(0, bytes) : null);
const crcsOf = (bytes: ByKind) => Object.fromEntries(Object.entries(bytes).map(([kind, of]) => [kind, crcOf(of)]));

export class SramSync {
  private latest: ByKind;
  private written: Record<Kind, number | null>;
  private queue: Promise<void> = Promise.resolve();
  private retries = 0;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private enabled = true;
  /** Length of the SRAM file in use. */
  private fileLength: number | null;
  /** CRC of the core's memory right after the load, if the file has another length: until the
   *  memory changes, the file stays as it is. */
  private resized: { memory: number | null; file: number | null } | null = null;
  /** Files that stay as they are: the core did not understand them. */
  private readonly untouchable = new Set<Kind>();

  constructor(
    private readonly data: DataDir,
    private readonly dir: string,
    private readonly names: DataFileNames,
    private readonly facts: SramFolderFacts,
    loaded: SaveBytes,
    private readonly isCardFile: (name: string) => boolean,
  ) {
    this.latest = this.byKind(loaded);
    this.written = crcsOf(this.latest);
    this.fileLength = loaded.sram?.length ?? null;
  }

  /** The names of cards come from the disc: nothing else than such a name becomes a file. */
  private byKind({ cards, ...fixed }: SaveBytes): ByKind {
    return { ...Object.fromEntries(Object.entries(cards).filter(([name]) => this.isCardFile(name))), ...fixed };
  }

  /** What our own core's memory holds with the files loaded: only changes from here on are
   *  progress, so a game that never saves leaves no file. Returns the names of the files
   *  that do not fit the core; they are left alone. */
  startFrom(saves: SaveBytes): string[] {
    const memory = this.byKind(saves);
    for (const kind of Object.keys(memory)) {
      const file = kind === "sram" || kind === "rtc" ? null : this.latest[kind];
      if (file && file.length !== memory[kind]?.length) this.untouchable.add(kind);
    }
    const sram = this.latest.sram;
    if (sram && sram.length !== memory.sram?.length) this.resized = { memory: crcOf(memory.sram), file: crcOf(sram) };
    this.latest = memory;
    this.written = crcsOf(memory);
    return [...this.untouchable].map((kind) => this.nameOf(kind, memory[kind]));
  }

  /** CRC of the save file that belongs to the game's SRAM now (state sidecars record it, and
   *  Continue compares it with the file); null = no SRAM. */
  sramCrc32(): number | null {
    const memory = crcOf(this.latest.sram);
    return this.resized && this.resized.memory === memory ? this.resized.file : crcOf(this.bytesOf("sram"));
  }

  /** What the file of `kind` gets. */
  private bytesOf(kind: Kind): Uint8Array | null {
    const memory = this.latest[kind];
    return kind === "sram" && memory ? sramInFile(memory, this.fileLength, this.facts.unsettledSram) : memory;
  }

  /** The same for the second save file. */
  saveFileCrc32(): number | null {
    return crcOf(this.latest.saveFile);
  }

  /** The same for the cards that are named after the game, by file name. */
  cardFilesCrc32(): Record<string, number> {
    const cards = Object.entries(this.latest).filter(([kind, bytes]) => bytes && this.isCardFile(kind) && !this.untouchable.has(kind));
    return Object.fromEntries(cards.map(([name, bytes]) => [name, crc32Update(0, bytes as Uint8Array)]));
  }

  /** Stops writing for this session (the player's save path was not the expected
   *  one: its bytes may belong to another file). */
  disable(): void {
    this.enabled = false;
    clearTimeout(this.retryTimer);
  }

  /** New bytes from the player; written when they differ from the file's. */
  accept({ sram = null, rtc = null, saveFile = null, cards = {} }: Partial<SaveBytes>): void {
    // A zero-length buffer means "no battery RAM": never create an empty file.
    for (const [kind, bytes] of Object.entries(this.byKind({ sram, rtc, saveFile, cards }))) {
      if (bytes?.length) this.latest[kind] = bytes;
    }
    this.retries = 0;
    this.schedule();
  }

  private schedule(): Promise<void> {
    this.queue = this.queue.then(() => this.writeDirty().catch((error) => this.onWriteError(error)));
    return this.queue;
  }

  /** Data folder path the bytes of `kind` go to now. */
  private pathOf(kind: Kind, bytes: Uint8Array): string {
    return `${this.dir}/${this.nameOf(kind, bytes)}`;
  }

  private nameOf(kind: Kind, bytes: Uint8Array | null): string {
    if (kind === "rtc") return this.names.rtc;
    if (kind === "saveFile") return this.names.saveFile ?? "";
    if (kind !== "sram") return kind;
    return sramToWrite(this.facts, bytes?.length ?? 0) === "webSram" ? this.names.webSram : this.names.sram;
  }

  private dirty(kind: Kind): Uint8Array | null {
    const bytes = this.latest[kind];
    if (this.untouchable.has(kind) || (kind === "saveFile" && !this.names.saveFile)) return null;
    return this.enabled && bytes && crcOf(bytes) !== this.written[kind] ? this.bytesOf(kind) : null;
  }

  /** Every file on its own: one that fails does not keep the others from being written. */
  private async writeDirty(): Promise<void> {
    const failures: unknown[] = [];
    for (const kind of Object.keys(this.latest)) {
      const bytes = this.dirty(kind);
      if (bytes) await this.write(kind, bytes).catch((error) => failures.push(error));
    }
    if (failures.length > 0) throw failures[0];
  }

  private async write(kind: Kind, bytes: Uint8Array): Promise<void> {
    const path = this.pathOf(kind, bytes);
    const memory = crcOf(this.latest[kind]);
    if (kind === "sram") await this.keepLongerFile(path, bytes.length);
    await this.data.writeFile(path, bytes);
    this.written[kind] = memory;
    // An older parked copy of this file must not beat these bytes at a retry.
    await removePendingSave(path).catch((error) => console.warn(`stale pending save ${path} not removed`, error));
    if (path.endsWith(`/${this.names.webSram}`)) this.facts.webSramExists = true;
    else if (kind === "sram") this.facts.sramLength = bytes.length;
    if (kind === "sram") [this.fileLength, this.resized] = [bytes.length, null];
  }

  /** The first write that shortens the file leaves a copy of it, as the desktop does. */
  private async keepLongerFile(path: string, length: number): Promise<void> {
    if (!this.resized || this.fileLength === null || length >= this.fileLength) return;
    const file = await this.data.readFile(path);
    if (file && file.size > length) await this.data.writeFile(`${path}.bak`, file);
  }

  private onWriteError(error: unknown): void {
    console.warn("SRAM write to the Data folder failed; kept in memory", error);
    const delay = RETRY_DELAYS_MS[this.retries];
    if (delay === undefined) return; // the next flush tries again
    this.retries += 1;
    clearTimeout(this.retryTimer);
    this.retryTimer = setTimeout(() => void this.schedule(), delay);
  }

  /** Last write at the end of the session; whatever still fails is parked for a
   *  later retry. Resolves to the Data folder paths that are parked, and to those that
   *  could not even be parked. */
  async finish(): Promise<{ parked: string[]; lost: string[] }> {
    clearTimeout(this.retryTimer);
    await this.schedule();
    const [parked, lost]: [string[], string[]] = [[], []];
    for (const kind of Object.keys(this.latest)) {
      const bytes = this.dirty(kind);
      if (!bytes) continue;
      const path = this.pathOf(kind, bytes);
      await parkPendingSave(path, bytes).then(
        () => parked.push(path),
        (error) => {
          console.error(`${path} could not be parked`, error);
          lost.push(path);
        },
      );
    }
    this.enabled = false;
    return { parked, lost };
  }
}
