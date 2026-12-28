// Which core plays a system in the browser: our own by default, EmulatorJS's if this build has
// none of ours or if the user chose the system's standard core (here, or in the desktop app on
// the same Data folder), and everything that depends on that: file names, bindings, the config layer.
import type { CoreOption, WebSystem } from "../catalog/web-systems";
import type { DataDir } from "../fs/data-dir";
import { coreChoicePath, parseCoreChoice } from "./core-choice-file";
import { dataFileNames, type DataFileNames } from "./game-data-paths";
import { ownCoreOf } from "./own-core-files";

interface PlayCoreBase {
  /** Name in listings and save-state sidecars. */
  id: string;
  displayName: string;
  names: DataFileNames;
  padActions: string[];
  coreLayerId: string | null;
  /** `OwnWebCore.unsettledSram`. */
  unsettledSram: number | null;
}
export interface EjsPlayCore extends PlayCoreBase {
  kind: "ejs";
  /** The core's save folder inside EmulatorJS (`/data/saves/<saveDir>/`). */
  saveDir: string;
}
export interface OwnPlayCore extends PlayCoreBase {
  kind: "own";
  wasmUrl: string;
  glueUrl: string | null;
  options: CoreOption[];
}
export type PlayCore = EjsPlayCore | OwnPlayCore;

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
    unsettledSram: null,
  };
}

export async function ownPlayCore(system: WebSystem): Promise<OwnPlayCore | null> {
  const own = ownCoreOf(system);
  if (!own) return null;
  const { core, wasmUrl, glueUrl } = own;
  return {
    kind: "own",
    id: core.id,
    displayName: core.displayName,
    wasmUrl,
    glueUrl,
    options: core.options,
    names: { ...(await dataFileNames()), sram: core.sramFile, rtc: core.rtcFile, saveFile: core.saveFile, wholeSaveFile: core.wholeSaveFile, hasCardFiles: core.hasCardFiles },
    padActions: [...system.padActions, ...core.extraPadActions.filter((action) => !system.padActions.includes(action))],
    coreLayerId: core.id,
    unsettledSram: core.unsettledSram,
  };
}

/** The core that plays `system` now; null when the browser has none. A chosen core that
 *  is not here (another desktop core, a newer version's) leaves the default. */
export async function playCoreOf(system: WebSystem, data: DataDir): Promise<PlayCore | null> {
  const [standard, own] = [await ejsPlayCore(system), await ownPlayCore(system)];
  if (!standard || !own) return standard ?? own;
  return (await storedCoreId(data, system.id)) === system.coreId ? standard : own;
}
