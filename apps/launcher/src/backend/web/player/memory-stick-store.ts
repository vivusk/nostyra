// The files that a game has on its memory stick, in its save folder. One save there is
// several files (crates/ipc-protocol memory_stick_saves.rs), and only all of them from the
// same moment are a save; a browser replaces one file at a time and can end between two. So
// a write is first a journal, one file with all that will change (`memory-stick.web.tmp`),
// then the files take their places, and at last the journal goes. As long as it is there, the
// next start finishes it. The folder may be shared with the desktop app or another browser:
// if the files of a save are neither the old nor the new ones, nothing is overwritten, and
// what was to be written stays beside them as `memory-stick.conflict-<time>`.
//
// Import-free except for types (node --test); the rule for paths is passed in.
import type { KeptFile } from "../../../player/core-module";
import type { DataDir } from "../fs/data-dir";

export type StickFolder = Pick<DataDir, "exists" | "readFile" | "writeFile" | "remove" | "list">;

export interface StickRule {
  /** wasm `stick_save_key`: the save that a file belongs to. */
  saveOf(path: string): string | undefined;
  crc32(bytes: Uint8Array): number;
  /** The desktop core's file for the same purpose. */
  coreWrite: string;
  /** Our journal. */
  webWrite: string;
}

/** A file of a save that changes: CRCs before and after, null where there is no file. The
 *  other files of the save are listed as well, with the same CRC twice. */
interface Change {
  path: string;
  old: number | null;
  now: number | null;
  /** Bytes in the journal, behind those of the changes before it. */
  size: number;
}

interface Journal {
  changes: Change[];
  bytes: Uint8Array[];
}

/** At the start of a journal, then the length of the list of changes (32 bits). */
const MAGIC = "NMS1";
const HEAD = MAGIC.length + 4;
const ASIDE = "memory-stick.conflict-";

const isWritten = ({ old, now }: Change) => now !== null && now !== old;

async function bytesOf(file: Blob): Promise<Uint8Array> {
  return new Uint8Array(await file.arrayBuffer());
}

export class MemoryStickStore {
  private readonly folder: StickFolder;
  private readonly dir: string;
  private readonly rule: StickRule;
  /** The files that the core has and their CRCs in the folder, once the journal is finished. */
  private known = new Map<string, number>();
  private before = this.known;
  /** Our journal may still be in the folder. */
  private unfinished = false;
  private asideName: string | null = null;

  constructor(folder: StickFolder, dir: string, rule: StickRule) {
    [this.folder, this.dir, this.rule] = [folder, dir, rule];
  }

  private at(path: string): string {
    return `${this.dir}/${path}`;
  }

  get journalPath(): string {
    return this.at(this.rule.webWrite);
  }

  /** Whether a file is kept: only those of saves are. */
  keeps(path: string): boolean {
    return this.rule.saveOf(path) !== undefined;
  }

  /** The last write is complete as a journal, but not all files have taken their places. */
  get isUnfinished(): boolean {
    return this.unfinished;
  }

  /** The file with everything that this session has saved, if somebody else has changed the
   *  same saves in the meantime. */
  get aside(): string | null {
    return this.asideName;
  }

  /** Before a game starts: finishes the last write, then the one that was parked, and reads
   *  the saves. `asides`: files with what does not fit any more. */
  async open(parked: Blob | null): Promise<{ files: KeptFile[]; asides: string[] }> {
    const last = await this.finishLast();
    const asides = last ? [last] : [];
    if (parked && !(await this.takeOver(parked))) asides.push(await this.setAside(parked));
    const files: KeptFile[] = [];
    for (const path of await this.list("")) {
      const file = await this.folder.readFile(this.at(path));
      if (file) files.push({ path, time: file.lastModified / 1000, bytes: await bytesOf(file) });
    }
    return { files, asides };
  }

  /** Finishes what an ended session has left in the folder. Returns the name of the file that
   *  keeps it if it does not fit any more. */
  async finishLast(): Promise<string | null> {
    return (await this.finish()) ? null : this.setAside();
  }

  /** What the core has understood of them; everything else stays as it is. */
  startFrom(files: readonly KeptFile[]): void {
    this.known = this.crcs(files);
  }

  /** Brings a write that was parked elsewhere to the folder. False: it does not fit any more,
   *  and nothing has changed. */
  async takeOver(parked: Blob): Promise<boolean> {
    if (!(await this.finish())) return false;
    const journal = await this.read(parked);
    if (journal === "cut") return true; // parking it was interrupted: there is nothing
    if (journal === "damaged" || !(await this.fits(journal))) return false;
    await this.folder.writeFile(this.journalPath, parked);
    return this.finish();
  }

  /** `files` are all that the core has. After an error the folder has what it had, or the
   *  whole journal (`isUnfinished`), and the same call goes on from there. */
  async write(files: readonly KeptFile[]): Promise<void> {
    await this.settle();
    const [now, changes] = this.changes(files);
    if (changes.length === 0) return;
    const journal = this.pack(changes, files);
    if (this.asideName) return this.folder.writeFile(this.at(this.asideName), journal);
    // One that another browser has left here.
    await this.finishLast();
    await this.folder.writeFile(this.journalPath, journal);
    [this.before, this.known, this.unfinished] = [this.known, now, true];
    await this.settle();
  }

  /** Finishes our own last write. */
  async settle(): Promise<void> {
    if (!this.unfinished) return;
    if (!(await this.finish())) {
      this.asideName = await this.setAside();
      this.known = this.before;
    }
    this.unfinished = false;
  }

  /** What `write` has not brought to the folder of these files, to be parked; and the names
   *  of the saves. */
  unwritten(files: readonly KeptFile[]): { journal: Blob; saves: string[] } | null {
    const [, changes] = this.changes(files);
    if (changes.length === 0) return null;
    const saves = new Set(changes.map(({ path }) => this.rule.saveOf(path) as string));
    return { journal: this.pack(changes, files), saves: [...saves] };
  }

  private crcs(files: readonly KeptFile[]): Map<string, number> {
    const ours = files.filter(({ path }) => this.keeps(path));
    return new Map(ours.map(({ path, bytes }) => [path, this.rule.crc32(bytes)]));
  }

  private changes(files: readonly KeptFile[]): [Map<string, number>, Change[]] {
    const now = this.crcs(files);
    const sizes = new Map(files.map(({ path, bytes }) => [path, bytes.length]));
    const all = [...new Set([...this.known.keys(), ...now.keys()])].map((path) => {
      const change = { path, old: this.known.get(path) ?? null, now: now.get(path) ?? null, size: 0 };
      if (isWritten(change)) change.size = sizes.get(path) ?? 0;
      return change;
    });
    const changed = new Set(all.filter(({ old, now }) => old !== now).map(({ path }) => this.rule.saveOf(path)));
    return [now, all.filter(({ path }) => changed.has(this.rule.saveOf(path)))];
  }

  private pack(changes: Change[], files: readonly KeptFile[]): Blob {
    const bytes = new Map(files.map((file) => [file.path, file.bytes]));
    const list = new TextEncoder().encode(JSON.stringify(changes));
    const length = new DataView(new ArrayBuffer(4));
    length.setUint32(0, list.length, true);
    const written = changes.filter(isWritten).map(({ path }) => bytes.get(path) as Uint8Array);
    return new Blob([MAGIC, length, list, ...written] as BlobPart[]);
  }

  /** "cut": it was never complete, so no file has been touched for it. */
  private async read(file: Blob): Promise<Journal | "cut" | "damaged"> {
    const all = await bytesOf(file);
    const magic = new TextDecoder().decode(all.subarray(0, MAGIC.length));
    if (!MAGIC.startsWith(magic)) return "damaged";
    if (all.length < HEAD) return "cut";
    const start = HEAD + new DataView(all.buffer).getUint32(MAGIC.length, true);
    if (all.length < start) return "cut";
    try {
      const changes = JSON.parse(new TextDecoder().decode(all.subarray(HEAD, start))) as Change[];
      const end = changes.reduce((sum, { size }) => sum + size, start);
      if (all.length < end) return "cut";
      let at = start;
      const bytes = changes.map(({ size }) => all.subarray(at, (at += size)));
      const isGood = (change: Change, i: number) =>
        this.keeps(change.path) && (!isWritten(change) || this.rule.crc32(bytes[i]) === change.now);
      return all.length === end && changes.every(isGood) ? { changes, bytes } : "damaged";
    } catch {
      return "damaged";
    }
  }

  /** Whether each file is still the old one or already the new one. */
  private async fits({ changes }: Journal): Promise<boolean> {
    try {
      for (const { path, old, now } of changes) {
        const file = await this.folder.readFile(this.at(path));
        // The browser makes a new file empty before it fills it.
        const crc = !file || (file.size === 0 && old === null) ? null : this.rule.crc32(await bytesOf(file));
        if (crc !== old && crc !== now) return false;
      }
      return true;
    } catch (error) {
      if (error instanceof TypeError) return false; // a name that the browser never allows
      throw error;
    }
  }

  /** Finishes the write whose journal is in the folder. False: it does not fit what is there
   *  now, or cannot be read. Then nothing has changed. */
  private async finish(): Promise<boolean> {
    if (await this.folder.exists(this.at(this.rule.coreWrite))) {
      throw new Error("The desktop app was interrupted while it saved this game. Start the game there once, then play it here.");
    }
    const file = await this.folder.readFile(this.journalPath);
    const journal = file ? await this.read(file) : "cut";
    if (journal === "damaged") return false;
    if (journal !== "cut") {
      if (!(await this.fits(journal))) return false;
      for (const [i, change] of journal.changes.entries()) {
        if (isWritten(change)) await this.folder.writeFile(this.at(change.path), journal.bytes[i]);
      }
      for (const { path } of journal.changes.filter(({ now }) => now === null)) await this.delete(path);
    }
    if (file) await this.folder.remove(this.journalPath);
    return true;
  }

  /** A save without files is a save without a folder, too: the desktop's cores would list it. */
  private async delete(path: string): Promise<void> {
    await this.folder.remove(this.at(path));
    let folder = path;
    for (;;) {
      folder = folder.slice(0, folder.lastIndexOf("/"));
      if (!this.keeps(`${folder}/x`) || (await this.folder.list(this.at(folder))).length > 0) return;
      await this.folder.remove(this.at(folder));
    }
  }

  /** Keeps a write that does not fit under another name: the one in the folder, or `parked`. */
  private async setAside(parked?: Blob): Promise<string> {
    let time = Date.now();
    while (await this.folder.exists(this.at(`${ASIDE}${time}`))) time += 1;
    const name = `${ASIDE}${time}`;
    const journal = parked ?? (await this.folder.readFile(this.journalPath));
    if (journal) await this.folder.writeFile(this.at(name), journal);
    if (!parked) await this.folder.remove(this.journalPath);
    return name;
  }

  /** Paths of all files of saves. Other folders of the stick (add-ons, caches) can be large
   *  and are not looked into. */
  private async list(before: string): Promise<string[]> {
    const paths: string[] = [];
    for (const { name, kind } of await this.folder.list(before ? this.at(before) : this.dir)) {
      const path = before ? `${before}/${name}` : name;
      if (name.includes("\\")) continue; // no path of the Data folder
      if (kind === "file") {
        if (this.keeps(path)) paths.push(path);
      } else if (path.split("/").length < 3 || this.keeps(`${path}/x`)) {
        paths.push(...(await this.list(path)));
      }
    }
    return paths;
  }
}
