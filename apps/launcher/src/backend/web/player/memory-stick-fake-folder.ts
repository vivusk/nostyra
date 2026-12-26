// For tests: a game's save folder in memory, where a write can stop after every single step.
import type { KeptFile } from "../../../player/core-module.ts";

export const DIR = "saves/psp/Game [6B47BB75]";

export type Files = Record<string, string>;
export const text = new TextEncoder();
export const kept = (files: Files): KeptFile[] => Object.entries(files).map(([path, bytes]) => ({ path, time: 0, bytes: text.encode(bytes) }));

/** A folder as `DataDir` shows it. `steps`: how many changes still work; then the page is
 *  closed (`isClosed`), or one change fails and the next ones work again. */
export class FakeFolder {
  files = new Map<string, Uint8Array>();
  folders = new Set<string>();
  steps = Infinity;
  isClosed = false;

  static of(files: Files): FakeFolder {
    const folder = new FakeFolder();
    for (const [path, bytes] of Object.entries(files)) folder.put(`${DIR}/${path}`, text.encode(bytes));
    return folder;
  }

  put(path: string, bytes: Uint8Array): void {
    this.files.set(path, bytes);
    for (let end = path.lastIndexOf("/"); end > 0; end = path.lastIndexOf("/", end - 1)) this.folders.add(path.slice(0, end));
  }

  private step(): void {
    if (this.steps > 0) this.steps -= 1;
    else {
      if (!this.isClosed) this.steps = Infinity;
      throw new Error("no more");
    }
  }

  private look(): void {
    if (this.isClosed && this.steps === 0) throw new Error("closed");
  }

  async exists(path: string): Promise<boolean> {
    this.look();
    return this.files.has(path);
  }

  async readFile(path: string): Promise<File | null> {
    this.look();
    const bytes = this.files.get(path);
    return bytes ? new File([bytes as BlobPart], "x", { lastModified: 5000 }) : null;
  }

  async writeFile(path: string, data: unknown): Promise<void> {
    const bytes = new Uint8Array(await new Blob([data as BlobPart]).arrayBuffer());
    const isNew = !this.files.has(path);
    this.step();
    // The browser makes a new file empty first.
    if (isNew) this.put(path, new Uint8Array());
    try {
      this.step();
    } catch (error) {
      if (isNew && !this.isClosed) this.files.delete(path);
      throw error;
    }
    this.put(path, bytes);
  }

  async remove(path: string): Promise<void> {
    this.step();
    if (!this.files.delete(path) && this.folders.has(path)) {
      if ((await this.list(path)).length > 0) throw new Error(`${path} is not empty`);
      this.folders.delete(path);
    }
  }

  async list(path = ""): Promise<{ name: string; kind: FileSystemHandleKind }[]> {
    this.look();
    const inside = (kind: FileSystemHandleKind) => (full: string) => ({ name: full.slice(path.length + 1), kind, full });
    const all = [...[...this.files.keys()].map(inside("file")), ...[...this.folders].map(inside("directory"))];
    return all.filter(({ full, name }) => full.startsWith(`${path}/`) && name && !name.includes("/"));
  }

  /** Reopens the page. */
  reopened(): FakeFolder {
    const folder = new FakeFolder();
    [folder.files, folder.folders] = [new Map(this.files), new Set(this.folders)];
    return folder;
  }

  content(): Files {
    const files = [...this.files].map(([path, bytes]) => [path.slice(DIR.length + 1), new TextDecoder().decode(bytes)]);
    return Object.fromEntries(files.sort(([a], [b]) => (a < b ? -1 : 1)));
  }

  saves(): string[] {
    return [...this.folders].filter((path) => /\/SAVEDATA\/[^/]+$/.test(path)).map((path) => path.slice(path.lastIndexOf("/") + 1)).sort();
  }
}

/** `run` with a page that is closed after each number of steps. */
export async function closedAfterEachStep(files: Files, run: (folder: FakeFolder) => Promise<unknown>, check: (folder: FakeFolder, step: number) => Promise<void>) {
  for (let step = 0; ; step += 1) {
    const folder = FakeFolder.of(files);
    [folder.steps, folder.isClosed] = [step, true];
    const isDone = await run(folder).then(() => true, () => false);
    await check(folder.reopened(), step);
    if (isDone) return step;
  }
}
