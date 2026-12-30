// The system registry as the web edition sees it (`system_catalog_json` from the
// wasm module, crates/web-bindings catalog_json.rs): one source for labels,
// extensions, the EmulatorJS core, DAT / metadat / thumbnail names.
import { playsInBrowser } from "../player/own-core-files";
import { loadWasm } from "../wasm/wasm-module";

export interface WebSystem {
  id: string;
  displayName: string;
  shortLabel: string;
  extensions: string[];
  padActions: string[];
  padLabels: { action: string; label: string }[];
  /** The system's standard core on the desktop; here EmulatorJS's core stands for it. */
  coreId: string;
  /** Display name of that core (Settings → BIOS). */
  coreName: string;
  media: "cartridge" | "disc";
  /** EmulatorJS core; null = it has none for this system. */
  webCore: { ejsCore: string; saveDir: string } | null;
  /** Our own core; null = none for this system. */
  ownCore: OwnWebCore | null;
  /** "touch": part of the picture is a touch screen; "aim": the player points at the picture. */
  pointer: "touch" | "aim" | null;
  coreLayerId: string | null;
  /** BIOS files the system's core can use (desktop core list; empty = none). */
  firmware: FirmwareFile[];
  datFile: string;
  metadatFile: string;
  thumbnailsRepo: string;
  /** Position in the Library system filter. */
  displayRank: number;
  /** Play online support of the desktop app for this system (the browser has none). */
  desktopNetplay: "yes" | "experimental" | "no";
  /** Largest desktop netplay room (players). */
  desktopNetplayPlayers: number;
}

export interface OwnWebCore {
  id: string;
  displayName: string;
  libraryStem: string;
  /** Files in the game's save folder. */
  sramFile: string;
  rtcFile: string;
  /** Second save file (memory card 2). */
  saveFile: string | null;
  /** The file with everything that a game saves, of any size; the core hands it over like the
   *  files of programs. */
  wholeSaveFile: string | null;
  /** Its memory cards are files named after the game. */
  hasCardFiles: boolean;
  /** How much battery RAM the core shows until the game has written (null: always the
   *  right amount). */
  unsettledSram: number | null;
  /** Pad actions beyond the system's (sticks). */
  extraPadActions: string[];
  /** What the player can choose for this system alone. */
  options: CoreOption[];
}

export interface CoreOption {
  key: string;
  label: string;
  /** Value and label; the first is what the core does by itself. */
  values: [string, string][];
  /** The core takes a new value while the game runs. */
  live: boolean;
  /** Dotted key of a config layer that keeps it. */
  setting: string;
}

export interface FirmwareFile {
  name: string;
  /** Console model ("SCPH-5501"). */
  model: string;
  md5: string;
  /** "JP" / "US" / "EU", or "ANY" (boots every region). */
  region: string;
  size: number;
  /** Folder below `system/` ("" = `system/` itself). */
  subdir: string;
}

let systems: Promise<WebSystem[]> | null = null;

/** Every registry system, registry order. */
export function allSystems(): Promise<WebSystem[]> {
  systems ??= loadWasm().then((module) => JSON.parse(module.system_catalog_json()) as WebSystem[]);
  return systems;
}

/** Systems the browser can play. */
export async function webSystems(): Promise<WebSystem[]> {
  return (await allSystems()).filter(playsInBrowser);
}

/** One system by id, or null. */
export async function systemById(id: string): Promise<WebSystem | null> {
  return (await allSystems()).find((system) => system.id === id) ?? null;
}
