// The file calls of the sync module (`crates/web-disk/src/host.rs`), on folders the page has:
// browser storage and folders the user picked. The module's paths are absolute; the longest
// mount that fits says which folder is meant. A new file is written beside the old one and
// takes its place when it is committed (`createWritable`).

/** Numbers of the calls, as in `Op` of host.rs. */
export const OP = {
  stat: 1,
  list: 2,
  createDirs: 3,
  removeFile: 4,
  removeDir: 5,
  rename: 6,
  openRead: 7,
  readAt: 8,
  closeRead: 9,
  create: 10,
  append: 11,
  commit: 12,
  discard: 13,
} as const;

/** Size of the pieces a file is read in (`PIECE` of web_fs.rs). */
const PIECE = 1024 * 1024;
const KIND_FILE = 1;
const KIND_DIR = 2;
const NAME_END = new Uint8Array(1);

export interface Mount {
  /** Absolute, without a slash at the end. */
  at: string;
  dir: FileSystemDirectoryHandle;
}

interface Writing {
  dir: FileSystemDirectoryHandle;
  name: string;
  /** There was no file of that name: nothing is left of it if the writing fails. */
  isNew: boolean;
  out: FileSystemWritableFileStream;
}

/** What a call answers: a number, or bytes that the module fetches with their length. */
export type Answer = number | Uint8Array<ArrayBuffer>;

/** Code of an error for the module (`error` of host.rs). */
export function errorCode(error: unknown): number {
  switch (error instanceof DOMException ? error.name : "") {
    case "NotFoundError":
      return 1;
    case "NotAllowedError":
    case "SecurityError":
      return 2;
    case "QuotaExceededError":
      return 3;
    case "NoModificationAllowedError":
    case "InvalidStateError":
      return 5;
    case "TypeMismatchError":
      return 8;
    default:
      return 9;
  }
}

const missing = (path: string) => new DOMException(path, "NotFoundError");
const isMissing = (error: unknown) => errorCode(error) === 1;

export class HostFiles {
  private readonly mounts: Mount[];
  private readonly reading = new Map<number, File>();
  private readonly writing = new Map<number, Writing>();
  private nextId = 1;

  constructor(mounts: Mount[]) {
    this.mounts = [...mounts].sort((a, b) => b.at.length - a.at.length);
  }

  async call(op: number, path: string, data: Uint8Array<ArrayBuffer>, number: number): Promise<Answer> {
    switch (op) {
      case OP.stat:
        return this.stat(path);
      case OP.list:
        return this.list(path);
      case OP.createDirs:
        await this.dir(path, true);
        return 0;
      case OP.removeFile: {
        const { dir, name } = await this.parent(path, false);
        await dir.getFileHandle(name); // a folder is not removed by this
        await dir.removeEntry(name);
        return 0;
      }
      case OP.removeDir: {
        const { dir, name } = await this.parent(path, false);
        await dir.removeEntry(name, { recursive: true });
        return 0;
      }
      case OP.rename:
        await this.rename(path, new TextDecoder().decode(data));
        return 0;
      case OP.openRead: {
        const { dir, name } = await this.parent(path, false);
        this.reading.set(this.nextId, await (await dir.getFileHandle(name)).getFile());
        return this.nextId++;
      }
      case OP.readAt: {
        const at = Math.floor(number / 2 ** 32) * PIECE;
        const file = this.reading.get(number % 2 ** 32);
        if (!file) throw missing("closed file");
        return new Uint8Array(await file.slice(at, at + PIECE).arrayBuffer());
      }
      case OP.closeRead:
        this.reading.delete(number);
        return 0;
      case OP.create:
        this.writing.set(this.nextId, await this.create(path));
        return this.nextId++;
      case OP.append:
        await this.written(number).out.write(data);
        return 0;
      case OP.commit: {
        const file = this.written(number);
        await file.out.close();
        this.writing.delete(number);
        return 0;
      }
      case OP.discard:
        await this.discard(number);
        return 0;
      default:
        throw new Error(`unknown call ${op}`);
    }
  }

  /** Throws away what a module that failed has left open. */
  async discardAll(): Promise<void> {
    this.reading.clear();
    for (const id of [...this.writing.keys()]) await this.discard(id);
  }

  private written(id: number): Writing {
    const file = this.writing.get(id);
    if (!file) throw missing("closed file");
    return file;
  }

  private async discard(id: number): Promise<void> {
    const file = this.writing.get(id);
    if (!file) return;
    this.writing.delete(id);
    await file.out.abort().catch(() => undefined);
    if (file.isNew) await file.dir.removeEntry(file.name).catch(() => undefined);
  }

  /** The folder of `path`; its missing parts are made with `create`. */
  private async dir(path: string, create: boolean): Promise<FileSystemDirectoryHandle> {
    const mount = this.mounts.find(({ at }) => path === at || path.startsWith(`${at}/`));
    if (!mount) throw missing(path);
    let dir = mount.dir;
    for (const part of path.slice(mount.at.length).split("/")) {
      if (part === "..") throw missing(path);
      if (part !== "" && part !== ".") dir = await dir.getDirectoryHandle(part, { create });
    }
    return dir;
  }

  private async parent(path: string, create: boolean) {
    const cut = path.lastIndexOf("/");
    const name = path.slice(cut + 1);
    if (name === "" || name === "." || name === "..") throw missing(path);
    return { dir: await this.dir(path.slice(0, cut), create), name };
  }

  private async stat(path: string): Promise<Uint8Array<ArrayBuffer>> {
    const bytes = new Uint8Array(17);
    const view = new DataView(bytes.buffer);
    if (this.mounts.some(({ at }) => at === path)) {
      bytes[16] = KIND_DIR;
      return bytes;
    }
    const { dir, name } = await this.parent(path, false);
    let handle: FileSystemFileHandle;
    try {
      handle = await dir.getFileHandle(name);
    } catch (error) {
      if (!(error instanceof DOMException) || error.name !== "TypeMismatchError") throw error;
      bytes[16] = KIND_DIR;
      return bytes;
    }
    const file = await handle.getFile();
    view.setFloat64(0, file.size, true);
    view.setFloat64(8, file.lastModified, true);
    bytes[16] = KIND_FILE;
    return bytes;
  }

  private async list(path: string): Promise<Uint8Array<ArrayBuffer>> {
    const parts: Uint8Array<ArrayBuffer>[] = [];
    const encoder = new TextEncoder();
    for await (const { kind, name } of (await this.dir(path, false)).values()) {
      parts.push(new Uint8Array([kind === "file" ? KIND_FILE : KIND_DIR]), encoder.encode(name), NAME_END);
    }
    return new Uint8Array(await new Blob(parts).arrayBuffer());
  }

  private async create(path: string): Promise<Writing> {
    const { dir, name } = await this.parent(path, false);
    const isNew = await dir.getFileHandle(name).then(
      () => false,
      (error) => {
        if (isMissing(error)) return true;
        throw error;
      },
    );
    const handle = await dir.getFileHandle(name, { create: true });
    try {
      return { dir, name, isNew, out: await handle.createWritable({ keepExistingData: false }) };
    } catch (error) {
      if (isNew) await dir.removeEntry(name).catch(() => undefined);
      throw error;
    }
  }

  /** Copies and then removes: a picked folder has no other way. A failure keeps the source. */
  private async rename(from: string, to: string): Promise<void> {
    const source = await this.parent(from, false);
    const file = await (await source.dir.getFileHandle(source.name)).getFile();
    const target = await this.create(to);
    const id = this.nextId++;
    this.writing.set(id, target);
    try {
      await target.out.write(file);
      await target.out.close();
      this.writing.delete(id);
    } catch (error) {
      await this.discard(id);
      throw error;
    }
    await source.dir.removeEntry(source.name);
  }
}
