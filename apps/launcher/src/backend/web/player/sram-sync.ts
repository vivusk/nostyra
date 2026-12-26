// SRAM write-back of one web play session: the player sends the core's SRAM (and
// clock, and memory card 2) whenever it saves them — on our 30 s / tab-hidden flush, in its
// own menu, and at exit — and only bytes whose CRC changed are written, atomically,
// to the game's save folder (`sram-rule.ts` picks save.srm or save.web.srm). A busy
// file (phase 00 D13) is retried after 1 s and 5 s, then at the next flush; bytes
// still unwritten when the session ends are parked (pending-saves.ts), never lost.
import type { DataDir } from "../fs/data-dir";
import { crc32Update } from "./crc32-stream";
import type { DataFileNames } from "./game-data-paths";
import { parkPendingSave, removePendingSave } from "./pending-saves";
import { sramInFile, sramToWrite, type SramFolderFacts } from "./sram-rule";

const RETRY_DELAYS_MS = [1_000, 5_000];

type Kind = "sram" | "rtc" | "saveFile";
const KINDS: readonly Kind[] = ["sram", "rtc", "saveFile"];

export type SaveBytes = Record<Kind, Uint8Array | null>;

const crcOf = (bytes: Uint8Array | null) => (bytes ? crc32Update(0, bytes) : null);

export class SramSync {
  private latest: SaveBytes;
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
  ) {
    this.written = { sram: crcOf(loaded.sram), rtc: crcOf(loaded.rtc), saveFile: crcOf(loaded.saveFile) };
    this.latest = { ...loaded };
    this.fileLength = loaded.sram?.length ?? null;
  }

  /** What our own core's memory holds with the files loaded: only changes from here on are
   *  progress, so a game that never saves leaves no file. False: the second save file
   *  does not fit the core and is left alone. */
  startFrom(memory: SaveBytes): boolean {
    const [file, card] = [this.latest.saveFile, memory.saveFile];
    if (file && file.length !== card?.length) this.untouchable.add("saveFile");
    const sram = this.latest.sram;
    if (sram && sram.length !== memory.sram?.length) this.resized = { memory: crcOf(memory.sram), file: crcOf(sram) };
    this.latest = { ...memory };
    this.written = { sram: crcOf(memory.sram), rtc: crcOf(memory.rtc), saveFile: crcOf(memory.saveFile) };
    return !this.untouchable.has("saveFile");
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

  /** Stops writing for this session (the player's save path was not the expected
   *  one: its bytes may belong to another file). */
  disable(): void {
    this.enabled = false;
    clearTimeout(this.retryTimer);
  }

  /** New bytes from the player; written when they differ from the file's. */
  accept({ sram, rtc, saveFile }: Partial<SaveBytes>): void {
    // A zero-length buffer means "no battery RAM": never create an empty file.
    if (sram?.length) this.latest.sram = sram;
    if (rtc?.length) this.latest.rtc = rtc;
    if (saveFile?.length) this.latest.saveFile = saveFile;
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

  private nameOf(kind: Kind, bytes: Uint8Array): string {
    if (kind === "rtc") return this.names.rtc;
    if (kind === "saveFile") return this.names.saveFile ?? "";
    return sramToWrite(this.facts, bytes.length) === "webSram" ? this.names.webSram : this.names.sram;
  }

  private dirty(kind: Kind): Uint8Array | null {
    const bytes = this.latest[kind];
    if (this.untouchable.has(kind) || (kind === "saveFile" && !this.names.saveFile)) return null;
    return this.enabled && bytes && crcOf(bytes) !== this.written[kind] ? this.bytesOf(kind) : null;
  }

  private async writeDirty(): Promise<void> {
    for (const kind of KINDS) {
      const bytes = this.dirty(kind);
      if (!bytes) continue;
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
   *  later retry. Resolves to the parked Data folder paths. */
  async finish(): Promise<string[]> {
    clearTimeout(this.retryTimer);
    await this.schedule();
    const parked: string[] = [];
    for (const kind of KINDS) {
      const bytes = this.dirty(kind);
      if (!bytes) continue;
      const path = this.pathOf(kind, bytes);
      await parkPendingSave(path, bytes);
      parked.push(path);
    }
    this.enabled = false;
    return parked;
  }
}
