// Copies of a game's in-game save before another core touches it, by the desktop's rule
// (crates/ipc-protocol core_switch_plan.rs through wasm).
import type { WebSystem } from "../catalog/web-systems";
import type { DataDir } from "../fs/data-dir";
import { loadWasm } from "../wasm/wasm-module";
import type { PlayCore } from "./play-core";

interface CoreSwitchPlan {
  copies: [string, string][];
  marker: string;
  firstStart: boolean;
}

/** Nothing happens for players who stay with the default core. */
export async function backupBeforeCoreSwitch(data: DataDir, savesDir: string, system: WebSystem, core: PlayCore): Promise<void> {
  if (!system.ownCore) return;
  const wasm = await loadWasm();
  const names = (await data.list(savesDir)).filter((entry) => entry.kind === "file").map((entry) => entry.name);
  // The browser's default core goes by the desktop default's name: it uses the same files.
  const coreId = core.kind === "own" ? core.id : system.coreId;
  const plan = JSON.parse(wasm.core_switch_plan(names, coreId, system.coreId, [system.ownCore.id])) as CoreSwitchPlan | null;
  if (!plan) return;
  if (plan.firstStart && plan.copies.length === 0) await data.writeFile(`${savesDir}/${plan.marker}`, new Uint8Array());
  for (const [name, copy] of plan.copies) {
    const file = await data.readFile(`${savesDir}/${name}`);
    if (file) await data.writeFile(`${savesDir}/${copy}`, file);
  }
}
