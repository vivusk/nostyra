// Which SRAM file the web player loads and writes in a game's save folder (plan Q3,
// phase 00 D7). Every MVP system was proven byte-compatible with the desktop core,
// so the web shares `save.srm` (+ `rtc.bin`). Only when the web core's SRAM has
// another length than the existing `save.srm` (an odd cartridge board) does it write
// `save.web.srm` instead, which it then prefers on load; the desktop never reads
// that file.
//
// A core that learns only from the game's own writes how large its memory is (our Nintendo
// DS core: `CoreSpec::unsettled_save_ram`) changes the length while it plays. The desktop has
// the same core, so there is no odd length: the web writes `save.srm` as the desktop does
// (apps/runner/src/sram_persistence.rs). Pure; one test per rule row.

/** Which SRAM file exists in the game folder (and how long `save.srm` is). */
export interface SramFolderFacts {
  webSramExists: boolean;
  /** Length of `save.srm`; null = no such file. */
  sramLength: number | null;
  /** How much memory the core shows until the game has written; null for all others. */
  unsettledSram: number | null;
}

export type SramFile = "sram" | "webSram";

/** The file to inject at start: `save.web.srm` first, else `save.srm`, else none. */
export function sramToLoad(facts: SramFolderFacts): SramFile | null {
  if (facts.webSramExists) return "webSram";
  return facts.sramLength === null ? null : "sram";
}

/** The file to write `webLength` bytes to. A session that loaded or wrote
 *  `save.web.srm` keeps writing it; otherwise `save.srm` unless an existing one has
 *  another length (never shrink or grow the desktop's file). */
export function sramToWrite(facts: SramFolderFacts, webLength: number): SramFile {
  if (facts.webSramExists) return "webSram";
  if (facts.unsettledSram !== null) return "sram";
  return facts.sramLength === null || facts.sramLength === webLength ? "sram" : "webSram";
}

/** What of the core's memory belongs into a save file of `fileLength` bytes: all, unless the
 *  core does not know the size yet (a state from before the first write brings that back) and
 *  there is nothing behind the length of the file. */
export function sramInFile(memory: Uint8Array, fileLength: number | null, unsettledSram: number | null): Uint8Array {
  if (fileLength === null || memory.length !== unsettledSram || fileLength > memory.length) return memory;
  return memory.subarray(fileLength).every((byte) => byte === 0xff) ? memory.subarray(0, fileLength) : memory;
}
