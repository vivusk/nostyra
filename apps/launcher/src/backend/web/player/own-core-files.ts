// The built cores of the web edition's own player (scripts/build-web-cores.*). A build
// without them offers only the EmulatorJS cores.
const urls = import.meta.glob<string>("../../../player/cores/*.wasm", { query: "?url", import: "default", eager: true });

/** Address of a core by its library stem; null when this build has none. */
export function ownCoreUrl(libraryStem: string): string | null {
  return urls[`../../../player/cores/${libraryStem}.wasm`] ?? null;
}
