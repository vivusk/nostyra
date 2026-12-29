// The worker cloud saves run in: hashing and copying never hold up the page.
/// <reference lib="webworker" />
import moduleUrl from "../wasm-cloud/nostyra_cloud.wasm?url";
import type { FromWorker, ToWorker } from "./cloud-messages.ts";
import { SyncModule } from "./sync-module.ts";

let compiled: Promise<WebAssembly.Module> | null = null;
let current: Promise<SyncModule> | null = null;
let running: SyncModule | null = null;

/** Kept from one request to the next, until a request fails: then its memory is not trusted. */
function loadModule(): Promise<SyncModule> {
  compiled ??= WebAssembly.compileStreaming(fetch(moduleUrl));
  compiled.catch(() => (compiled = null)); // offline: the next request asks again
  current ??= compiled.then((module) => SyncModule.load(module));
  return current;
}

async function run({ id, request, folders }: Extract<ToWorker, { kind: "run" }>): Promise<void> {
  try {
    running = await loadModule();
    const answer = await running.run(request, folders);
    self.postMessage({ id, answer } satisfies FromWorker);
  } catch (error) {
    current = null;
    console.error("cloud saves: the sync failed", error);
    const reason = error instanceof Error ? error.message : String(error);
    self.postMessage({ id, answer: { kind: "skipped", reason } } satisfies FromWorker);
  } finally {
    running = null;
  }
}

self.onmessage = ({ data }: MessageEvent<ToWorker>) => {
  if (data.kind === "stop") self.postMessage({ applying: running?.stop() ?? false } satisfies FromWorker);
  else void run(data);
};
