// Which core plays a system in the browser: EmulatorJS's by default, or our own if the
// user chose it (Settings, or the desktop app on the same Data folder), and everything
// that depends on that: file names, bindings, the config layer.
import type { OwnWebCore, WebSystem } from "../catalog/web-systems";
import type { DataDir } from "../fs/data-dir";
import { coreChoicePath, parseCoreChoice } from "./core-choice-file";
import { dataFileNames, type DataFileNames } from "./game-data-paths";
import { ownCoreUrl } from "./own-core-files";

interface PlayCoreBase {
  /** Name in listings and save-state sidecars. */
  id: string;
  displayName: string;
  names: DataFileNames;
  padActions: string[];
  coreLayerId: string | null;
}
export interface EjsPlayCore extends PlayCoreBase {
  kind: "ejs";
  /** The core's save folder inside EmulatorJS (`/data/saves/<saveDir>/`). */
  saveDir: string;
}
export interface OwnPlayCore extends PlayCoreBase {
  kind: "own";
  wasmUrl: string;
}
export type PlayCore = EjsPlayCore | OwnPlayCore;

/** Our own core of a system, if this build has it. */
export function ownCoreOf(system: WebSystem): { core: OwnWebCore; wasmUrl: string } | null {
  const wasmUrl = system.ownCore && ownCoreUrl(system.ownCore.libraryStem);
  return system.ownCore && wasmUrl ? { core: system.ownCore, wasmUrl } : null;
}

export async function storedCoreId(data: DataDir, systemId: string): Promise<string | null> {
  return parseCoreChoice(await data.readText(coreChoicePath(systemId)));
}

export async function ejsPlayCore(system: WebSystem): Promise<EjsPlayCore | null> {
  if (!system.webCore) return null;
  return {
    kind: "ejs",
    id: system.webCore.ejsCore,
    displayName: `${system.webCore.ejsCore} (EmulatorJS)`,
    saveDir: system.webCore.saveDir,
    names: await dataFileNames(),
    padActions: system.padActions,
    coreLayerId: system.coreLayerId,
  };
}

export async function ownPlayCore(system: WebSystem): Promise<OwnPlayCore | null> {
  const own = ownCoreOf(system);
  if (!own) return null;
  const { core, wasmUrl } = own;
  return {
    kind: "own",
    id: core.id,
    displayName: core.displayName,
    wasmUrl,
    names: { ...(await dataFileNames()), sram: core.sramFile, rtc: core.rtcFile, saveFile: core.saveFile },
    padActions: [...system.padActions, ...core.extraPadActions.filter((action) => !system.padActions.includes(action))],
    coreLayerId: core.id,
  };
}

/** The core that plays `system` now; null when the browser has none. A chosen core that
 *  is not here (another desktop core, a newer version's) leaves the default. */
export async function playCoreOf(system: WebSystem, data: DataDir): Promise<PlayCore | null> {
  if (!system.webCore) return null;
  const own = await ownPlayCore(system);
  const isChosen = own !== null && (await storedCoreId(data, system.id)) === own.id;
  return isChosen ? own : ejsPlayCore(system);
}
