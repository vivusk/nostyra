// Messages between the player page (own-player.ts) and the thread the core runs on
// (core-worker.ts).
import type { KeptFile, MemoryKind, PointerPlace } from "./core-module";

/** What the page keeps in files, as far as the game has it. */
export type SavedMemory = Record<MemoryKind, Uint8Array | null> & {
  /** Memory cards that the core names after the game, by file name. */
  cards: Record<string, Uint8Array>;
};

export interface GameFile {
  /** Where the core finds it; a sheet names its tracks beside it. */
  path: string;
  file: File;
}

export interface GameStart {
  wasmUrl: string;
  /** The JavaScript of a core that has some (`CoreGlue`). */
  glueUrl: string | null;
  /** The file to start, one of `files`. */
  path: string;
  files: GameFile[];
  /** The core reads the files piece by piece (discs). */
  onDemand: boolean;
  memory: SavedMemory;
  /** What programs on the machine have made before (a memory stick). */
  keptFiles: KeptFile[];
  loadState: Uint8Array | null;
  /** Chosen values of the core's options, by key. */
  options: Record<string, string>;
}

export type ToWorker =
  | { type: "start"; game: GameStart; canvas: OffscreenCanvas; audio: MessagePort }
  | { type: "control"; player: number; id: number; value: number }
  | { type: "option"; key: string; value: string }
  /** The pen, or null when it is lifted. */
  | { type: "pointer"; at: PointerPlace | null }
  | { type: "run"; running: boolean }
  /** Size of the picture on the screen, in its pixels. */
  | { type: "resize"; width: number; height: number }
  | { type: "reset" }
  | { type: "load-state"; state: Uint8Array }
  | { type: "read-memory" }
  /** Answered by `state` with the same number. */
  | { type: "save-state"; request: number };

export type FromWorker =
  | { type: "started"; core: { name: string; version: string }; memory: SavedMemory; keptFiles: KeptFile[]; notices: string[] }
  | { type: "aspect"; ratio: number }
  | { type: "memory"; memory: SavedMemory }
  /** All files that programs have made, each time that one of them has changed. */
  | { type: "kept-files"; files: KeptFile[] }
  | { type: "state"; request: number; state: Uint8Array | null; screenshot: Uint8Array | null }
  | { type: "message"; text: string }
  /** The game is over: it did not start, or the core stopped. */
  | { type: "failed"; message: string };

/** To the audio thread: the rate first, then samples. */
export type ToAudio = { gameRate: number } | Int16Array;
