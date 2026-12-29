// Settings → Emulator cores and the states other cores have kept, on the web
// (src-tauri core_choice_commands.rs, other_core_states.rs).
import type { OtherCoreStates, SystemCoreChoice } from "../../../api/tauri-commands-core-choice";
import { systemById, webSystems, type WebSystem } from "../catalog/web-systems";
import type { DataDir } from "../fs/data-dir";
import { clearForPlay, syncCoreChoices } from "../cloud/cloud-jobs";
import { currentDataDir, dataFolderStatus } from "../fs/data-folder";
import { coreChoicePath, coreChoiceText } from "../player/core-choice-file";
import { ownCoreOf } from "../player/own-core-files";
import { ejsPlayCore, storedCoreId } from "../player/play-core";
import { commandError, type CommandTable } from "../web-command-table";
import { otherCoreStates } from "./state-commands";

async function choiceOf(system: WebSystem, data: DataDir): Promise<SystemCoreChoice | null> {
  const [standard, own] = [await ejsPlayCore(system), ownCoreOf(system)?.core];
  if (!standard || !own) return null;
  const stored = await storedCoreId(data, system.id);
  const known = stored === null || stored === own.id || stored === system.coreId;
  return {
    systemId: system.id,
    systemName: system.displayName,
    storedCoreId: stored,
    effectiveCoreId: stored === system.coreId ? system.coreId : own.id,
    unavailable: known ? null : { id: stored, displayName: stored },
    options: [
      { coreId: own.id, displayName: own.displayName, experimental: true, available: true },
      { coreId: system.coreId, displayName: standard.displayName, experimental: false, available: true },
    ],
  };
}

async function coreChoices(): Promise<SystemCoreChoice[]> {
  const data = await currentDataDir();
  const systems = [...(await webSystems())].sort((a, b) => a.displayRank - b.displayRank);
  const choices = await Promise.all(systems.map((system) => choiceOf(system, data)));
  return choices.filter((choice): choice is SystemCoreChoice => choice !== null);
}

async function setCoreChoice(systemId: string, coreId: string): Promise<void> {
  const system = await systemById(systemId);
  if (!system || (coreId !== system.coreId && coreId !== ownCoreOf(system)?.core.id)) {
    throw commandError("invalid", "This core is not available in the browser.");
  }
  if ((await dataFolderStatus()).needsAccess) {
    throw commandError("invalid", "Nostyra cannot reach your Data folder right now. Use “Reconnect” and try again.");
  }
  await clearForPlay();
  await (await currentDataDir()).writeFile(coreChoicePath(systemId), coreChoiceText(coreId)).catch((error) => {
    throw commandError("storage", `Cannot save the core choice: ${String(error)}`);
  });
  void syncCoreChoices().catch((error) => console.warn("cloud saves: core choice not synced", error));
}

export const coreChoiceCommands: CommandTable = {
  get_core_choices: () => coreChoices(),
  set_core_choice: ({ systemId, coreId }) => setCoreChoice(String(systemId), String(coreId)),
  get_other_core_states: ({ gameId }): Promise<OtherCoreStates[]> => otherCoreStates(Number(gameId)),
};
