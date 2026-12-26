// The shared rule for the files of a memory stick (crates/ipc-protocol memory_stick_saves.rs)
// from the wasm module, as memory-stick-store.ts takes it.
import { loadWasm } from "../wasm/wasm-module";
import { crc32Update } from "./crc32-stream";
import { dataFileNames } from "./game-data-paths";
import type { StickRule } from "./memory-stick-store";

export async function stickRule(): Promise<StickRule> {
  const { stick_save_key } = await loadWasm();
  const { stickCoreWrite, stickWebWrite } = await dataFileNames();
  return { saveOf: stick_save_key, crc32: (bytes) => crc32Update(0, bytes), coreWrite: stickCoreWrite, webWrite: stickWebWrite };
}
