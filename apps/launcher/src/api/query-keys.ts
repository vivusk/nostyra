// TanStack Query keys. Backend events write into / invalidate these
// (see hooks/use-backend-event-sync.ts).
import type { GameListQuery } from "./tauri-commands";

export const queryKeys = {
  setup: ["setup"] as const,
  folders: ["folders"] as const,
  summary: ["summary"] as const,
  /** Under the summary prefix: refreshed whenever the summary is. */
  librarySystems: ["summary", "systems"] as const,
  systems: ["systems"] as const,
  /** Play refused for a missing core: the install prompt's state (null = closed). */
  coreInstallPrompt: ["core-install-prompt"] as const,
  /** Play refused for a missing BIOS dump (PS2): the picker prompt's state (null = closed). */
  biosRequiredPrompt: ["bios-required-prompt"] as const,
  gamesRoot: ["games"] as const,
  games: (query: GameListQuery) => ["games", query] as const,
  coreStatus: ["core-status"] as const,
  /** The core chosen for each system (Settings → Emulator cores). */
  coreChoices: ["core-choices"] as const,
  /** Live scan progress (null = idle), seeded by get_scan_progress, updated by events. */
  scanProgress: ["scan-progress"] as const,
  /** Game being read for the first time while the user waits (null = none), event-driven only. */
  gameRead: ["game-read"] as const,
  scanZipArchives: ["scan-zip-archives"] as const,
  /** Live core download progress (null = idle), event-driven only. */
  coreDownload: ["core-download"] as const,
  /** Current game session (null = none). */
  session: ["session"] as const,
  gameRoot: ["game"] as const,
  game: (gameId: number) => ["game", gameId] as const,
  deleteGameRomPaths: (gameId: number) => ["delete-game-rom-paths", gameId] as const,
  genres: ["genres"] as const,
  home: ["home"] as const,
  /** Live artwork job progress (null = idle), seeded by get_artwork_progress. */
  artworkProgress: ["artwork-progress"] as const,
  artworkCacheStats: ["artwork-cache-stats"] as const,
  artworkAutoFetch: ["artwork-auto-fetch"] as const,
  gameplayConfigRoot: ["gameplay-config"] as const,
  /** Effective + layer values for one game, or the global defaults (`null`). */
  gameplayConfig: (gameId: number | null) => ["gameplay-config", gameId] as const,
  saveStatesRoot: ["save-states"] as const,
  saveStates: (gameId: number) => ["save-states", gameId] as const,
  /** Under the game's save states: refreshed whenever they are. */
  otherCoreStates: (gameId: number) => ["save-states", gameId, "other-cores"] as const,
  /** Binding names, labels and defaults (static for the app's lifetime). */
  inputCatalog: ["input-catalog"] as const,
  /** Label style of the last captured pad. */
  gamepadLabelStyle: ["gamepad-label-style"] as const,
  /** BIOS files and what each region boots, per core with BIOS files. */
  bios: ["bios"] as const,
  memoryCards: (gameId: number) => ["memory-cards", gameId] as const,
  /** Files the last scan could not add (reasons), shown by the scan problems dialog. */
  scanProblems: ["scan-problems"] as const,
  /** What the last scan has to say about games that it did add. */
  scanNotes: ["scan-notes"] as const,
  /** Scan problems dialog open (true) or closed. */
  scanProblemsOpen: ["scan-problems-open"] as const,
  /** RetroAchievements login (null = logged out). */
  raAccount: ["ra-account"] as const,
  achievementsCapabilities: ["achievements-capabilities"] as const,
  gameAchievementsRoot: ["game-achievements"] as const,
  /** One game's achievement snapshot view (Detail tab). */
  gameAchievements: (gameId: number) => ["game-achievements", gameId] as const,
  /** Update checker status (one automatic check per launch; never invalidated). */
  updateStatus: ["update-status"] as const,
  resumeInfoRoot: ["resume-info"] as const,
  resumeInfo: (gameId: number) => ["resume-info", gameId] as const,
  /** Settings → Cloud saves status; refetched on `cloud-status-changed`. */
  cloudStatus: ["cloud-status"] as const,
  cloudGameStatusRoot: ["cloud-game-status"] as const,
  /** Detail chip state of one game. */
  cloudGameStatus: (gameId: number) => ["cloud-game-status", gameId] as const,
  /** Live library pass progress `{ done, total }` (null = idle), event-driven only. */
  cloudPassProgress: ["cloud-pass-progress"] as const,
  /** Game whose saves the Play path is pulling ("Syncing saves…"; null = none). */
  cloudPrePlay: ["cloud-pre-play"] as const,
  /** Conflict dialog opened outside the Play path (chip, single pass conflict). */
  cloudConflictPrompt: ["cloud-conflict-prompt"] as const,
  /** Bulk conflict dialog after a pass with ≥ 2 conflicts: the game ids (null = closed). */
  cloudBulkPrompt: ["cloud-bulk-prompt"] as const,
  /** The window close waits for a cloud upload (modal until the app exits). */
  cloudClosingWait: ["cloud-closing-wait"] as const,
  /** Online room shown by the lobby dialog (null = none); fed by netplay events. */
  netplayLobby: ["netplay-lobby"] as const,
  /** Room counts polled by the lobby dialog until the runner reports the roster. */
  netplayRoomStatus: (code: string) => ["netplay-room-status", code] as const,
};

/** What the UI knows about the running game. */
export interface GameSessionState {
  gameId: number;
  /** "launching" until the runner reports Started (or the launch timeout passes). */
  phase: "launching" | "playing";
  /** Play online: the overlay says "Opening room…" / "Joining room…". */
  online?: "host" | "join";
}
