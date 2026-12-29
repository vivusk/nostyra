// Runs the sync module (`crates/web-cloud-sync`) in the page's worker. The module is written
// for files that answer at once; the browser's do not, so its calls suspend it
// (WebAssembly JavaScript Promise Integration). One request at a time.
import type { SyncAnswer, SyncFolders, SyncRequest } from "./cloud-messages.ts";
import { errorCode, HostFiles } from "./host-files.ts";

/** Not in TypeScript's library yet. */
interface PromiseIntegration {
  Suspending: new (f: (...args: never[]) => Promise<unknown>) => WebAssembly.ImportValue;
  promising: (f: WebAssembly.ExportValue) => () => Promise<number>;
}

const integration = WebAssembly as unknown as Partial<PromiseIntegration>;

/** Whether this browser can suspend a module; without it there are no cloud saves. */
export const canSuspendModules = typeof integration.Suspending === "function" && typeof integration.promising === "function";

interface ModuleExports {
  memory: WebAssembly.Memory;
  request(len: number): number;
  run: WebAssembly.ExportValue;
  response(): number;
  stop(): number;
}

/** Where the module finds the folders (`wasm_entry.rs`). */
export function mountsOf({ data, notes, backups, cloud }: SyncFolders) {
  return [
    { at: "/data", dir: data },
    { at: "/data/cloud", dir: notes },
    { at: "/data/cloud/backups", dir: backups },
    { at: "/cloud", dir: cloud },
  ];
}

export class SyncModule {
  private files = new HostFiles([]);
  /** The answer of the last call, until the module takes it. */
  private kept: Uint8Array<ArrayBuffer> = new Uint8Array();

  private readonly exports: ModuleExports;

  private constructor(exports: ModuleExports) {
    this.exports = exports;
  }

  static async load(module: WebAssembly.Module): Promise<SyncModule> {
    const { Suspending } = integration as PromiseIntegration;
    // The imports are made before the exports they work on.
    const self: { module: SyncModule | null } = { module: null };
    const loaded = () => self.module as SyncModule;
    const host = {
      call: new Suspending((...args: [number, number, number, number, number, number]) => loaded().call(...args)),
      take: (to: number) => loaded().take(to),
      clock: () => Date.now(),
      zone: () => new Date().getTimezoneOffset(),
      running: () => performance.now(),
      random: (to: number, len: number) => crypto.getRandomValues(loaded().view(to, len)),
      print: (level: number, text: number, len: number) => loaded().print(level, text, len),
    };
    const instance = await WebAssembly.instantiate(module, { nostyra_host: host });
    self.module = new SyncModule(instance.exports as unknown as ModuleExports);
    return self.module;
  }

  async run(request: SyncRequest, folders: SyncFolders): Promise<SyncAnswer> {
    this.files = new HostFiles(mountsOf(folders));
    try {
      const text = new TextEncoder().encode(JSON.stringify(request));
      this.view(this.exports.request(text.length), text.length).set(text);
      const run = (integration as PromiseIntegration).promising(this.exports.run);
      const len = await run();
      return JSON.parse(this.text(this.exports.response(), len)) as SyncAnswer;
    } finally {
      await this.files.discardAll();
    }
  }

  /** The running request ends early. True: files are just being put in place, and that is
   *  finished first. */
  stop(): boolean {
    return this.exports.stop() === 1;
  }

  /** The memory moves when it grows, so nobody may keep this. */
  private view(at: number, len: number): Uint8Array<ArrayBuffer> {
    return new Uint8Array(this.exports.memory.buffer as ArrayBuffer, at, len);
  }

  private text(at: number, len: number): string {
    return new TextDecoder().decode(this.view(at, len));
  }

  private async call(op: number, text: number, textLen: number, data: number, dataLen: number, number: number): Promise<number> {
    try {
      const answer = await this.files.call(op, this.text(text, textLen), this.view(data, dataLen).slice(), number);
      if (typeof answer === "number") return answer;
      this.kept = answer;
      return answer.length;
    } catch (error) {
      if (errorCode(error) !== 1) console.warn("cloud saves: file call failed", op, error);
      return -errorCode(error);
    }
  }

  private take(to: number): void {
    this.view(to, this.kept.length).set(this.kept);
    this.kept = new Uint8Array();
  }

  private print(level: number, text: number, len: number): void {
    const line = `cloud saves: ${this.text(text, len)}`;
    if (level === 0) console.error(line);
    else if (level === 1) console.warn(line);
    else console.info(line);
  }
}
