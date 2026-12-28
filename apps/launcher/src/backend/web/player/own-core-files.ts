// The built cores of the web edition's own player (scripts/build-web-cores.*). A build
// without them offers only the EmulatorJS cores.
import type { OwnWebCore, WebSystem } from "../catalog/web-systems";

const urls = import.meta.glob<string>("../../../player/cores/*.wasm", { query: "?url", import: "default", eager: true });
/** What some of them need besides (scripts/web-core-glue.mjs). */
const glueUrls = import.meta.glob<string>("../../../player/cores/*.js", { query: "?url&no-inline", import: "default", eager: true });

/** Our own core of a system, if this build has it. */
export function ownCoreOf(system: WebSystem): { core: OwnWebCore; wasmUrl: string; glueUrl: string | null } | null {
  const core = system.ownCore;
  const wasmUrl = core && urls[`../../../player/cores/${core.libraryStem}.wasm`];
  if (!core || !wasmUrl) return null;
  return { core, wasmUrl, glueUrl: glueUrls[`../../../player/cores/${core.libraryStem}.js`] ?? null };
}

/** Files that only the desktop's core of their system reads. */
const DESKTOP_IMAGES = ["cdi", "wia", "wbfs", "elf"];

/** Whether the browser can open a game file of a system it plays. */
export function opensInBrowser(system: WebSystem, extension: string): boolean {
  return playsInBrowser(system) && !DESKTOP_IMAGES.includes(extension);
}

/** Whether the browser has a core for the system; the others need the desktop app. */
export function playsInBrowser(system: WebSystem): boolean {
  return system.webCore !== null || ownCoreOf(system) !== null;
}
