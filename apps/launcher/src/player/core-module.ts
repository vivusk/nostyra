// One of Nostyra's own cores as a WebAssembly module: the page's side of
// crates/nostyra-core-kit/src/web_exports.rs. Import-free (node --test runs it with the
// real cores).

/** Memory kept in files (`SavedMemory` in the kit). */
export const MEMORY = { battery: 0, clock: 1, saveFile: 2 } as const;
export type MemoryKind = keyof typeof MEMORY;

interface CoreExports {
  memory: WebAssembly.Memory;
  web_buffer(size: number): number;
  web_answer(): number;
  web_describe_core(): number;
  web_set_time(utc: number, local: number): void;
  web_add_file(number: number, length: number): void;
  web_start(pathLength: number): number;
  web_reset(): void;
  web_set_pad(port: number, buttons: number, leftX: number, leftY: number, rightX: number, rightY: number): void;
  web_has_pointer(): number;
  web_set_pointer(pressed: number, x: number, y: number): void;
  web_run(video: number, audio: number): void;
  web_fps(): number;
  web_sample_rate(): number;
  web_aspect_ratio(): number;
  web_picture(): number;
  web_picture_width(): number;
  web_picture_height(): number;
  web_samples(): number;
  web_sample_count(): number;
  web_read_memory(kind: number): number;
  web_write_memory(kind: number): number;
  web_named_file_name(index: number): number;
  web_read_named_file(index: number): number;
  web_write_named_file(index: number): number;
  web_files_version(): number;
  web_read_files(): number;
  web_write_files(): number;
  web_save_state(): number;
  web_load_state(): number;
  web_take_message(): number;
}

/** Reads `size` bytes at `offset` of a file the core was offered, at once. */
export type ReadFile = (number: number, offset: number, size: number) => Uint8Array;

export interface CorePicture {
  /** RGBA; a view that is good until the core is called again. */
  pixels: Uint8ClampedArray<ArrayBuffer>;
  width: number;
  height: number;
}

/** A file that a program on the machine has made, for instance on a memory stick. */
export interface KeptFile {
  /** Relative to the game's save folder. */
  path: string;
  /** The last change, in seconds since 1970. */
  time: number;
  bytes: Uint8Array;
}

/** In front of each file (`KeptFile::pack` in the kit): lengths of path and bytes, time. */
const FILE_HEAD = 16;

/** Where the pen is on the picture, right and down: from -0x7FFF to 0x7FFF. */
export type PointerPlace = readonly [number, number];

/** A controller: libretro joypad bits, and the sticks as right / down of left and right. */
export interface PadInput {
  buttons: number;
  sticks: readonly [number, number, number, number];
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

export class CoreModule {
  private readonly core: CoreExports;

  private constructor(instance: WebAssembly.Instance) {
    this.core = instance.exports as unknown as CoreExports;
  }

  static async create(module: WebAssembly.Module, readFile: ReadFile): Promise<CoreModule> {
    const read = (number: number, offset: number, to: number, size: number): number => {
      try {
        const bytes = readFile(number, offset, size);
        if (bytes.length !== size) return 0;
        new Uint8Array(core.core.memory.buffer, to, size).set(bytes);
        return 1;
      } catch (error) {
        console.error("the core could not read the game file", error);
        return 0;
      }
    };
    const core: CoreModule = new CoreModule(await WebAssembly.instantiate(module, { page: { read_file: read } }));
    return core;
  }

  /** Copies `parts` into the core's buffer, one after the other. */
  private put(...parts: Uint8Array[]): void {
    let at = this.core.web_buffer(parts.reduce((sum, part) => sum + part.length, 0));
    // Making room may have moved the memory: look at it only now.
    const memory = new Uint8Array(this.core.memory.buffer);
    for (const part of parts) {
      memory.set(part, at);
      at += part.length;
    }
  }

  /** A copy of the answer that has just come. */
  private take(length: number): Uint8Array<ArrayBuffer> {
    return new Uint8Array(this.core.memory.buffer, this.core.web_answer(), length).slice() as Uint8Array<ArrayBuffer>;
  }

  /** Name and version as save-state sidecars record them. */
  describe(): { name: string; version: string } {
    const [name, version = ""] = decoder.decode(this.take(this.core.web_describe_core())).split(" ");
    return { name, version };
  }

  /** Tells cartridges with a clock the time. */
  setTime(date: Date): void {
    const utc = Math.floor(date.getTime() / 1000);
    this.core.web_set_time(utc, utc - date.getTimezoneOffset() * 60);
  }

  /** Offers a file that the core reads through `ReadFile`, before `start`. */
  addFile(number: number, path: string, length: number): void {
    this.put(encoder.encode(path));
    this.core.web_add_file(number, length);
  }

  /** Starts the game at `path`; `data` is empty for a game read on demand. Throws the
   *  core's reason. */
  start(path: string, data: Uint8Array): void {
    const name = encoder.encode(path);
    this.put(name, data);
    if (!this.core.web_start(name.length)) throw new Error(this.takeMessage() ?? "The core cannot run this file.");
  }

  reset(): void {
    this.core.web_reset();
  }

  setPad(port: number, { buttons, sticks }: PadInput): void {
    this.core.web_set_pad(port, buttons, ...sticks);
  }

  /** Part of the picture is a touch screen. */
  get hasPointer(): boolean {
    return this.core.web_has_pointer() !== 0;
  }

  setPointer(at: PointerPlace | null): void {
    this.core.web_set_pointer(Number(at !== null), ...(at ?? [0, 0]));
  }

  /** Runs one frame; what is not wanted saves time. */
  run(video: boolean, audio: boolean): void {
    this.core.web_run(Number(video), Number(audio));
  }

  get fps(): number {
    return this.core.web_fps();
  }

  get sampleRate(): number {
    return this.core.web_sample_rate();
  }

  get aspectRatio(): number {
    return this.core.web_aspect_ratio();
  }

  picture(): CorePicture {
    const [width, height] = [this.core.web_picture_width(), this.core.web_picture_height()];
    const pixels = new Uint8ClampedArray(this.core.memory.buffer as ArrayBuffer, this.core.web_picture(), width * height * 4);
    return { pixels, width, height };
  }

  /** A copy of the last frame's samples, interleaved stereo. */
  samples(): Int16Array<ArrayBuffer> {
    const samples = new Int16Array(this.core.memory.buffer, this.core.web_samples(), this.core.web_sample_count());
    return samples.slice() as Int16Array<ArrayBuffer>;
  }

  /** A copy, or null if the game has none. */
  readMemory(kind: MemoryKind): Uint8Array<ArrayBuffer> | null {
    const length = this.core.web_read_memory(MEMORY[kind]);
    return length > 0 ? this.take(length) : null;
  }

  /** False: the game has no such memory, or the file does not fit it. */
  writeMemory(kind: MemoryKind, bytes: Uint8Array): boolean {
    this.put(bytes);
    return this.core.web_write_memory(MEMORY[kind]) !== 0;
  }

  /** Names of the save files that the core names after the game (memory cards). */
  namedFiles(): string[] {
    const names: string[] = [];
    for (;;) {
      const length = this.core.web_named_file_name(names.length);
      if (length === 0) return names;
      names.push(decoder.decode(this.take(length)));
    }
  }

  /** A copy; `index` as in `namedFiles`. */
  readNamedFile(index: number): Uint8Array<ArrayBuffer> {
    return this.take(this.core.web_read_named_file(index));
  }

  /** False: the file has another length than the memory. */
  writeNamedFile(index: number, bytes: Uint8Array): boolean {
    this.put(bytes);
    return this.core.web_write_named_file(index) !== 0;
  }

  /** Another number each time that `readFiles` has something new. */
  get filesVersion(): number {
    return this.core.web_files_version();
  }

  /** All complete files that programs have made. Their bytes are parts of one copy. */
  readFiles(): KeptFile[] {
    const packed = this.take(this.core.web_read_files());
    const view = new DataView(packed.buffer);
    const files: KeptFile[] = [];
    for (let at = 0; at < packed.length; ) {
      const path = at + FILE_HEAD;
      const bytes = path + view.getUint32(at, true);
      const end = bytes + view.getUint32(at + 4, true);
      const time = Number(view.getBigUint64(at + 8, true));
      files.push({ path: decoder.decode(packed.subarray(path, bytes)), time, bytes: packed.subarray(bytes, end) });
      at = end;
    }
    return files;
  }

  /** Hands back such files, once, before the first frame, also if there are none. Throws the
   *  core's reason. */
  writeFiles(files: readonly KeptFile[]): void {
    const parts = files.flatMap(({ path, time, bytes }) => {
      const [name, head] = [encoder.encode(path), new DataView(new ArrayBuffer(FILE_HEAD))];
      head.setUint32(0, name.length, true);
      head.setUint32(4, bytes.length, true);
      head.setBigUint64(8, BigInt(Math.max(0, Math.floor(time))), true);
      return [new Uint8Array(head.buffer), name, bytes];
    });
    this.put(...parts);
    if (!this.core.web_write_files()) throw new Error(this.takeMessage() ?? "The core cannot use the saved files.");
  }

  saveState(): Uint8Array<ArrayBuffer> | null {
    const length = this.core.web_save_state();
    return length > 0 ? this.take(length) : null;
  }

  /** False, and nothing has changed: not a state of this game and core. */
  loadState(state: Uint8Array): boolean {
    this.put(state);
    return this.core.web_load_state() !== 0;
  }

  /** Something the core wants to tell the player, once. */
  takeMessage(): string | null {
    const length = this.core.web_take_message();
    return length > 0 ? decoder.decode(this.take(length)) : null;
  }
}
