// The built cores of the web edition's own player (scripts/build-web-cores.*). A build
// without them offers only the EmulatorJS cores.
import type { OwnWebCore, WebSystem } from "../catalog/web-systems";

const urls = import.meta.glob<string>("../../../player/cores/*.wasm", { query: "?url", import: "default", eager: true });

/** Our own core of a system, if this build has it. */
export function ownCoreOf(system: WebSystem): { core: OwnWebCore; wasmUrl: string } | null {
  const core = system.ownCore;
  const wasmUrl = core && urls[`../../../player/cores/${core.libraryStem}.wasm`];
  return core && wasmUrl ? { core, wasmUrl } : null;
}

/** Whether the browser has a core for the system; the others need the desktop app. */
export function playsInBrowser(system: WebSystem): boolean {
  return system.webCore !== null || ownCoreOf(system) !== null;
}
