// For tests: folders in memory with the browser's interface, as far as the sync uses it.
const missing = (name: string) => new DOMException(name, "NotFoundError");
const otherKind = (name: string) => new DOMException(name, "TypeMismatchError");

export class FakeFile {
  readonly kind = "file";
  bytes = new Uint8Array();
  modified = 0;

  readonly name: string;
  private readonly disk: FakeDisk;

  constructor(name: string, disk: FakeDisk) {
    [this.name, this.disk] = [name, disk];
  }

  async getFile(): Promise<File> {
    return new File([this.bytes], this.name, { lastModified: this.modified });
  }

  async createWritable() {
    const parts: BlobPart[] = [];
    return {
      write: async (part: BlobPart) => {
        this.disk.step();
        parts.push(part);
      },
      close: async () => {
        this.disk.step();
        this.bytes = new Uint8Array(await new Blob(parts).arrayBuffer());
        this.modified = this.disk.now();
      },
      abort: async () => undefined,
    };
  }
}

/** Clock and faults shared by the folders of one test. */
export class FakeDisk {
  /** How many writes still work; then the storage is full. */
  steps = Infinity;
  onStep = () => undefined as void;
  private time = 1_700_000_000_000;

  now(): number {
    return (this.time += 1000);
  }

  step(): void {
    this.onStep();
    if (this.steps-- <= 0) throw new DOMException("full", "QuotaExceededError");
  }
}

export class FakeDirectory {
  readonly kind = "directory";
  readonly entries = new Map<string, FakeFile | FakeDirectory>();

  readonly name: string;
  readonly disk: FakeDisk;

  constructor(name = "", disk = new FakeDisk()) {
    [this.name, this.disk] = [name, disk];
  }

  async getDirectoryHandle(name: string, options?: { create?: boolean }): Promise<FakeDirectory> {
    const found = this.entries.get(name);
    if (found instanceof FakeFile) throw otherKind(name);
    if (found) return found;
    if (!options?.create) throw missing(name);
    const made = new FakeDirectory(name, this.disk);
    this.entries.set(name, made);
    return made;
  }

  async getFileHandle(name: string, options?: { create?: boolean }): Promise<FakeFile> {
    const found = this.entries.get(name);
    if (found instanceof FakeDirectory) throw otherKind(name);
    if (found) return found;
    if (!options?.create) throw missing(name);
    const made = new FakeFile(name, this.disk);
    this.entries.set(name, made);
    return made;
  }

  async removeEntry(name: string, options?: { recursive?: boolean }): Promise<void> {
    const found = this.entries.get(name);
    if (!found) throw missing(name);
    if (found instanceof FakeDirectory && found.entries.size > 0 && !options?.recursive) {
      throw new DOMException(name, "InvalidModificationError");
    }
    this.entries.delete(name);
  }

  async *values(): AsyncGenerator<FakeFile | FakeDirectory> {
    yield* [...this.entries.values()];
  }

  /** As the code under test sees it. */
  get handle(): FileSystemDirectoryHandle {
    return this as unknown as FileSystemDirectoryHandle;
  }

  /** The folder at `path`, made if need be. */
  at(path: string): FakeDirectory {
    let dir: FakeDirectory = this;
    for (const part of path.split("/").filter(Boolean)) {
      const next = dir.entries.get(part) ?? new FakeDirectory(part, this.disk);
      if (next instanceof FakeFile) throw otherKind(part);
      dir.entries.set(part, next);
      dir = next;
    }
    return dir;
  }

  put(path: string, bytes: Uint8Array | string): void {
    const cut = path.lastIndexOf("/");
    const file = new FakeFile(path.slice(cut + 1), this.disk);
    file.bytes = new Uint8Array(typeof bytes === "string" ? new TextEncoder().encode(bytes) : bytes);
    file.modified = this.disk.now();
    this.at(path.slice(0, Math.max(cut, 0))).entries.set(file.name, file);
  }

  /** Every file below, by path. */
  files(prefix = ""): Map<string, Uint8Array> {
    const found = new Map<string, Uint8Array>();
    for (const [name, entry] of this.entries) {
      if (entry instanceof FakeFile) found.set(prefix + name, entry.bytes);
      else for (const [path, bytes] of entry.files(`${prefix}${name}/`)) found.set(path, bytes);
    }
    return found;
  }

  text(path: string): string | null {
    const bytes = this.files().get(path);
    return bytes ? new TextDecoder().decode(bytes) : null;
  }
}
