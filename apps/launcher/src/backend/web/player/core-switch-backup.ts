// Copies of a game's in-game save before another core touches it, by the desktop's rule
// (crates/ipc-protocol core_switch_plan.rs through wasm).
import type { KeptFile } from "../../../player/core-module";
import type { WebSystem } from "../catalog/web-systems";
import type { DataDir } from "../fs/data-dir";
import { loadWasm } from "../wasm/wasm-module";
import { backUpStick } from "./memory-stick-backup";
import type { PlayCore } from "./play-core";

interface CoreSwitchPlan {
  copies: [string, string][];
  marker: string;
  firstStart: boolean;
}

/** Nothing happens for players who stay with the default core. `stick`: the files of the game's
 *  memory stick. */
export async function backupBeforeCoreSwitch(data: DataDir, savesDir: string, system: WebSystem, core: PlayCore, stick: readonly KeptFile[]): Promise<void> {
  if (!system.ownCore) return;
  const wasm = await loadWasm();
  const names = (await data.list(savesDir)).filter((entry) => entry.kind === "file").map((entry) => entry.name);
  // The browser's default core goes by the desktop default's name: it uses the same files.
  const coreId = core.kind === "own" ? core.id : system.coreId;
  const plan = JSON.parse(wasm.core_switch_plan(names, coreId, system.coreId, [system.ownCore.id])) as CoreSwitchPlan | null;
  if (!plan) return;
  const { stick_save_key: saveOf, stick_copy_name, save_of_stick_copy } = wasm;
  const rule = { saveOf, copyName: (path: string) => stick_copy_name(path, coreId), saveOfCopy: (name: string) => save_of_stick_copy(name, coreId) };
  const stickCopies = await backUpStick(data, savesDir, names, stick, rule);
  if (plan.firstStart && plan.copies.length + stickCopies === 0) await data.writeFile(`${savesDir}/${plan.marker}`, new Uint8Array());
  for (const [name, copy] of plan.copies) {
    const file = await data.readFile(`${savesDir}/${name}`);
    if (file) await data.writeFile(`${savesDir}/${copy}`, file);
  }
}
