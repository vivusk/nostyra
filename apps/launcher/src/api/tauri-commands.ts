// Typed wrappers over the Rust commands (src-tauri/src/commands). Tauri maps
// camelCase argument names to the Rust snake_case parameters.
import { invoke } from "../backend";
import type { StateSlotId } from "./tauri-commands-gameplay";

export type GameSort = "recently-played" | "title" | "play-time" | "recently-added";
/** `played` = played at least once (Home only, not a Library pill). */
export type GameFilter = "all" | "recently-played" | "unplayed" | "needs-review" | "favorites" | "missing" | "played";

export interface GameListQuery {
  search?: string;
  sort: GameSort;
  filter: GameFilter;
  /** Exact genre; omitted = any. */
  genre?: string;
  /** Platform id (system filter); omitted = every system. */
  platform?: string;
  limit?: number;
}

export interface Game {
  id: number;
  platformId: string;
  folderId: number | null;
  romPath: string;
  fileSize: number;
  crc32: string;
  sha1: string;
  title: string;
  region: string | null;
  /** Full No-Intro name; null = not identified ("needs review"). */
  datName: string | null;
  addedAt: number;
  /** File not found on the last scan. */
  missing: boolean;
  totalPlayS: number;
  lastPlayedAt: number | null;
  genre: string | null;
  releaseYear: number | null;
  developer: string | null;
  favorite: boolean;
  /** Absolute paths of cached art (null = none); pass through `assetUrl`. */
  coverPath: string | null;
  heroPath: string | null;
  /** Changes only when the cover file is rewritten (cache-bust param). */
  coverCheckedAt: number | null;
}

export interface LibrarySummary {
  total: number;
  matched: number;
  needsReview: number;
  /** ROM file not found on the last scan. */
  missing: number;
}

export interface LibraryFolder {
  id: number;
  path: string;
  addedAt: number;
}

/** One registry core (`get_setup_state`); none is required to finish setup. */
export interface CoreSetupStatus {
  id: string;
  displayName: string;
  installed: boolean;
  /** Shipped with the app: never offered for download. */
  bundled: boolean;
  /** Still being tested (the Nostyra cores). */
  experimental: boolean;
  /** System ids it plays. */
  systems: string[];
}

export interface DesktopSetup {
  dataChosen: boolean;
  unavailable: LibraryFolder[];
}

export interface SetupState {
  hasFolders: boolean;
  android?: boolean;
  ios?: boolean;
  cores: CoreSetupStatus[];
  datMissing: boolean;
  dataRoot: string;
  dataFolderChangeSupported?: boolean;
  scanning: boolean;
  artworkFetching: boolean;
  coreDownloading: boolean;
  activeGameId: number | null;
  /** Web only. Desktop checks its data location and saved paths via desktopSetup. */
  dataFolderChosen?: boolean;
}

export interface CoreStatus {
  installed: boolean;
  path: string | null;
  version: string | null;
  downloading: boolean;
}

export interface ScanProgress {
  folderPath: string;
  filesTotal: number;
  filesDone: number;
  currentPath: string | null;
}

/** Shape of every command error (Rust `CommandError`). */
export interface CommandError {
  kind: string;
  message: string;
  /** `core_missing` only: the core to install. */
  coreId?: string;
}

/** Readable text for anything a command may reject with. */
export function errorMessage(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as CommandError).message);
  }
  return String(error);
}

export const commands = {
  desktopSetup: () => invoke<DesktopSetup>("desktop_setup"),
  getSetupState: () => invoke<SetupState>("get_setup_state"),
  listLibraryFolders: () => invoke<LibraryFolder[]>("list_library_folders"),
  addLibraryFolder: (path: string) => invoke<LibraryFolder>("add_library_folder", { path }),
  /** The ROM folder chosen in the Windows installer: answered once, then null. */
  takeInstallerRomFolder: () => invoke<string | null>("take_installer_rom_folder"),
  removeLibraryFolder: (id: number) => invoke<boolean>("remove_library_folder", { id }),
  listGames: (query: GameListQuery) => invoke<Game[]>("list_games", { query }),
  librarySummary: () => invoke<LibrarySummary>("library_summary"),
  /** Deletes a missing game's row, play history, saves, config and cached art. */
  removeMissingGame: (gameId: number) => invoke<void>("remove_missing_game", { gameId }),
  /** Same for every missing game; returns how many were removed. */
  removeAllMissingGames: () => invoke<number>("remove_all_missing_games"),
  /** Files that Delete game would permanently remove from the library folder. */
  deleteGameRomPaths: (gameId: number) => invoke<string[]>("delete_game_rom_paths", { gameId }),
  deleteGame: (gameId: number, deleteSaves: boolean, expectedRomPaths: string[]) =>
    invoke<void>("delete_game", { gameId, deleteSaves, expectedRomPaths }),
  startScan: () => invoke<void>("start_scan"),
  cancelScan: () => invoke<void>("cancel_scan"),
  getScanProgress: () => invoke<ScanProgress | null>("get_scan_progress"),
  getScanZipArchives: () => invoke<boolean>("get_scan_zip_archives"),
  /** Persists the setting and starts or queues a library rescan. */
  setScanZipArchives: (enabled: boolean) => invoke<void>("set_scan_zip_archives", { enabled }),
  getCoreStatus: (coreId: string) => invoke<CoreStatus>("get_core_status", { coreId }),
  downloadCore: (coreId: string) => invoke<void>("download_core", { coreId }),
  /** First step of Play: reads a game that a scan only listed (can take minutes, reported by
   *  `game-read-progress`). False when the user cancelled. */
  prepareGame: (gameId: number) => invoke<boolean>("prepare_game", { gameId }),
  cancelPrepareGame: (gameId: number) => invoke<void>("cancel_prepare_game", { gameId }),
  /** Starts the game; `loadState` (0–9, or "auto" = Continue from the resume point)
   *  loads that save state at start. */
  playGame: (gameId: number, loadState?: StateSlotId) =>
    invoke<void>("play_game", { gameId, loadState: loadState ?? null }),
  getActiveSession: () => invoke<number | null>("get_active_session"),
  /** nostyra.com/privacy/ in the system browser (Settings → About). */
  openPrivacyPolicy: () => invoke<void>("open_privacy_policy"),
};
