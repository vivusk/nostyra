// Everything a web game start needs, gathered before the player opens (desktop
// `play_game` + runner start-up): the game row, its browser core, the Data folder
// save folder and config, the content File, BIOS files, the SRAM to inject (the
// D7 rule) and the state to load. Errors here reject Play with a toast; nothing is
// running yet.
import type { StateSlotId } from "../../../api/tauri-commands-gameplay";
import { systemById, type WebSystem } from "../catalog/web-systems";
import { getGame } from "../db/game-queries";
import type { DataDir } from "../fs/data-dir";
import { currentDataDir, dataFolderStatus } from "../fs/data-folder";
import { loadWasm } from "../wasm/wasm-module";
import { commandError } from "../web-command-table";
import { codeFromKeyName } from "../../../lib/keyboard-event-code";
import type { KeptFile } from "../../../player/core-module";
import { playerInput } from "../../../lib/web-input-map";
import { scanBios } from "./bios-files";
import { prepareContent, prepareOwnContent } from "./content-prepare";
import { backupBeforeCoreSwitch } from "./core-switch-backup";
import { gameSavesDir, type GameKey } from "./game-data-paths";
import { coreOptionsOf, resolveGameConfig, resumeSettings } from "./game-config";
import { playsInBrowser } from "./own-core-files";
import { playCoreOf, type EjsPlayCore, type OwnPlayCore, type PlayCore } from "./play-core";
import { EMULATORJS_VERSION, playerSavePaths, type OwnPlayerBoot, type PlayerBoot } from "./player-messages";
import { openRomFolder, type RomFolder } from "./rom-files";
import { sramToLoad, type SramFolderFacts } from "./sram-rule";
import type { MemoryStickStore } from "./memory-stick-store";
import { openStick } from "./memory-stick-sync";
import type { SaveBytes } from "./sram-sync";
import { readWebState } from "./web-state-slots";

export interface PlayLaunch {
  gameId: number;
  romPath: string;
  sha1: string;
  system: WebSystem;
  core: PlayCore;
  data: DataDir;
  /** `saves/<system>/<entry>`. */
  savesDir: string;
  facts: SramFolderFacts;
  loaded: SaveBytes;
  /** Whether a file is a memory card of this core that is named after its game. */
  isCardFile: (name: string) => boolean;
  /** Where the files of programs go (a memory stick); null: the core has none. */
  stick: MemoryStickStore | null;
  patchCrc32: number | null;
  autoSave: boolean;
  boot: PlayerBoot | OwnPlayerBoot;
}

/** `play_game`'s checks, in the desktop's order and wording. */
async function playableGame(gameId: number) {
  const game = await getGame(gameId);
  if (!game) throw commandError("invalid", "This game is no longer in the library.");
  if (game.missing) throw commandError("invalid", "The ROM file was not found. Rescan your library.");
  const system = await systemById(game.platformId);
  if (!system || !playsInBrowser(system)) {
    throw commandError("unsupported", `${system?.displayName ?? game.platformId} games need the desktop app.`);
  }
  if ((await dataFolderStatus()).needsAccess) {
    throw commandError("invalid", "Nostyra cannot reach your Data folder right now. Use “Reconnect” and press Play again.");
  }
  return { game, system };
}

/** What both kinds of core get, besides the content. */
interface Loaded {
  saved: SaveBytes;
  /** Of programs on the machine; only our own cores have them. */
  keptFiles: KeptFile[];
  state: Uint8Array | null;
  notice: string | null;
  input: PlayerBoot["input"];
  options: Record<string, string>;
}

type Prepared<Boot> = { boot: Boot; patchCrc32: number | null };

async function ejsBoot(
  folder: RomFolder,
  system: WebSystem,
  core: EjsPlayCore,
  data: DataDir,
  { saved, state, notice, input }: Loaded,
): Promise<Prepared<PlayerBoot>> {
  const { rom, patchCrc32 } = await prepareContent(folder, system);
  const paths = playerSavePaths(core.saveDir);
  const saves: Record<string, Uint8Array> = {};
  if (saved.sram) saves[paths.sram] = saved.sram;
  if (saved.rtc) saves[paths.rtc] = saved.rtc;
  const bios: Record<string, Uint8Array> = {};
  for (const file of await scanBios(data, system.firmware)) {
    if (file.valid) bios[file.fileName] = new Uint8Array(await file.file.arrayBuffer());
  }
  const pathToData = `${import.meta.env.BASE_URL}emulatorjs/${EMULATORJS_VERSION}/`;
  return { boot: { kind: "ejs", core: core.id, rom, pathToData, saves, bios, loadState: state, notice, input }, patchCrc32 };
}

async function ownBoot(
  folder: RomFolder,
  system: WebSystem,
  core: OwnPlayCore,
  { saved, keptFiles, state, notice, input, options }: Loaded,
): Promise<Prepared<OwnPlayerBoot>> {
  const { path, files, onDemand, patchCrc32 } = await prepareOwnContent(folder, system);
  const memory = { battery: saved.sram, clock: saved.rtc, saveFile: saved.saveFile, cards: saved.cards };
  const absolute = (url: string) => new URL(url, location.href).href;
  const urls = { wasmUrl: absolute(core.wasmUrl), glueUrl: core.glueUrl && absolute(core.glueUrl) };
  const game = { ...urls, path, files, onDemand, memory, keptFiles, loadState: state, options };
  return { boot: { kind: "own", game, notice, input, pointer: system.pointer, options: core.options }, patchCrc32 };
}

export async function preparePlay(gameId: number, loadState: StateSlotId | null): Promise<PlayLaunch> {
  const { game, system } = await playableGame(gameId);
  const folder = await openRomFolder(game.romPath);
  const data = await currentDataDir();
  const core = await playCoreOf(system, data);
  if (!core) throw commandError("unsupported", `${system.displayName} games need the desktop app.`);
  const { names } = core;
  const key: GameKey = {
    platformId: game.platformId,
    sha1: game.sha1,
    romFileName: folder.relative.slice(folder.relative.lastIndexOf("/") + 1),
  };
  const savesDir = await gameSavesDir(data, key);
  const config = await resolveGameConfig(data, system, core.coreLayerId, key);

  const sramFile = await data.readFile(`${savesDir}/${names.sram}`);
  const facts: SramFolderFacts = {
    webSramExists: await data.exists(`${savesDir}/${names.webSram}`),
    sramLength: sramFile ? sramFile.size : null,
    unsettledSram: core.unsettledSram,
  };
  const source = sramToLoad(facts);
  const saved: SaveBytes = {
    sram: source ? await data.readBytes(`${savesDir}/${source === "webSram" ? names.webSram : names.sram}`) : null,
    rtc: await data.readBytes(`${savesDir}/${names.rtc}`),
    saveFile: names.saveFile ? await data.readBytes(`${savesDir}/${names.saveFile}`) : null,
    cards: {},
  };
  const wasm = await loadWasm();
  const isCardFile = (name: string) => names.hasCardFiles === true && wasm.is_card_file_name(name);
  for (const { name, kind } of names.hasCardFiles ? await data.list(savesDir) : []) {
    const card = kind === "file" && isCardFile(name) ? await data.readBytes(`${savesDir}/${name}`) : null;
    if (card) saved.cards[name] = card;
  }

  let state: Uint8Array | null = null;
  let notice: string | null = null;
  if (loadState !== null) {
    const read = await readWebState(data, savesDir, loadState, core);
    if ("bytes" in read) state = read.bytes;
    else notice = `${read.refusal} Started fresh.`;
  }
  const stick = core.kind === "own" ? await openStick(data, savesDir) : null;
  if (stick?.notice) notice = notice ? `${notice} ${stick.notice}` : stick.notice;
  const options = core.kind === "own" ? coreOptionsOf(config, core.options) : {};
  const loaded: Loaded = { saved, keptFiles: stick?.files ?? [], state, notice, input: playerInput(config, core.padActions, codeFromKeyName), options };
  const { boot, patchCrc32 } =
    core.kind === "own"
      ? await ownBoot(folder, system, core, loaded)
      : await ejsBoot(folder, system, core, data, loaded);
  // Last: nothing above has written, except to finish an interrupted write of a memory stick,
  // and the core touches the files only from here on.
  await backupBeforeCoreSwitch(data, savesDir, system, core, stick?.files ?? []).catch((error) => {
    throw commandError("storage", `Cannot back up the in-game save before the core change: ${String(error)}`);
  });
  return {
    gameId,
    romPath: game.romPath,
    sha1: game.sha1,
    system,
    core,
    data,
    savesDir,
    facts,
    loaded: saved,
    isCardFile,
    stick: stick?.store ?? null,
    patchCrc32,
    autoSave: resumeSettings(config).autoSave,
    boot,
  };
}
