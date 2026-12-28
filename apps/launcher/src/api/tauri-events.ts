// Events pushed by the backend (src-tauri/src/app_events.rs).
import type { ScanProgress } from "./tauri-commands";
import type { SyncGameResult } from "./tauri-commands-cloud";
import type { CoreFallbackReason } from "./tauri-commands-core-choice";

export const EVENTS = {
  scanProgress: "scan-progress",
  scanFinished: "scan-finished",
  /** A game somebody waits for is being read for the first time (`GameReadProgressEvent`). */
  gameReadProgress: "game-read-progress",
  /** `{ gameId }`: read, failed or cancelled. */
  gameReadEnded: "game-read-ended",
  /** `{ gameId }`: a game listed before it was read has its saves and settings now. */
  gameIdentified: "game-identified",
  coreDownloadProgress: "core-download-progress",
  coreDownloadFinished: "core-download-finished",
  sessionStarted: "session-started",
  sessionLaunchTimeout: "session-launch-timeout",
  sessionEnded: "session-ended",
  artworkProgress: "artwork-progress",
  artworkUpdated: "artwork-updated",
  artworkFinished: "artwork-finished",
  /** `{ gameId }`: the runner rewrote the game's achievement snapshot. */
  achievementsChanged: "achievements-changed",
  /** The stored RetroAchievements login was rejected and deleted. */
  raLoggedOut: "ra-logged-out",
  /** Cloud library pass progress: `{ done, total }` units (startup, Sync now, "for all"). */
  cloudSyncProgress: "cloud-sync-progress",
  /** `{ gameId? }`: cloud status / one game's sync state changed (refetch). */
  cloudStatusChanged: "cloud-status-changed",
  cloudPostSessionSync: "cloud-post-session-sync",
  /** Window close held until a cloud upload ends (no payload). */
  cloudClosingWait: "cloud-closing-wait",
  /** Online session news from the runner (`NetplayEventPayload`). */
  netplayEvent: "netplay-event",
  /** Play used the default core: the chosen one is not available here
   *  (`CoreFallbackNoticeEvent`; once per system and core in one run of the app). */
  coreFallbackNotice: "core-fallback-notice",
  /** The cloud sync may have changed the core chosen for some systems (no payload). */
  coreChoicesChanged: "core-choices-changed",
} as const;

export interface CloudSyncProgressEvent {
  done: number;
  total: number;
}

export interface CloudStatusChangedEvent {
  /** Set by single-game jobs; absent after a pass, sign-out or a pushed session. */
  gameId?: number;
}

export interface CloudPostSessionSyncEvent {
  gameId: number;
  syncId: number;
  result: SyncGameResult | null;
}

export interface CoreFallbackNoticeEvent {
  systemName: string;
  /** The chosen core's name, or the stored id when this version does not know it. */
  wantedName: string;
  usedName: string;
  reason: CoreFallbackReason;
}

export type ScanProgressEvent = ScanProgress;

export interface GameReadProgressEvent {
  gameId: number;
  /** Bytes. */
  done: number;
  total: number;
}

export interface ArtworkProgressEvent {
  done: number;
  total: number;
  currentTitle: string | null;
}

export interface ArtworkUpdatedEvent {
  gameId: number;
}

export interface ArtworkFinishedEvent {
  cached: number;
  notFound: number;
  failed: number;
  /** Offline / network trouble: nothing stored, retried next time. */
  transient: number;
  cancelled: boolean;
  error: string | null;
}

export interface ScanFinishedEvent {
  added: number;
  updated: number;
  missing: number;
  relinked: number;
  skipped: number;
  failedFiles: number;
  /** Why files were not added (first 100; `failedFiles` counts all). */
  failures: ScanProblem[];
  /** What to know about games that were added (first 100). */
  notes: ScanProblem[];
  cancelled: boolean;
  error: string | null;
  /** Web edition only: games found whose system the browser cannot play. */
  desktopOnly?: number;
}

/** A file a scan could not add, or has a note about, with a readable reason. */
export interface ScanProblem {
  path: string;
  reason: string;
}

export interface CoreDownloadProgressEvent {
  coreId: string;
  bytesDone: number;
  bytesTotal: number | null;
}

export interface CoreDownloadFinishedEvent {
  coreId: string;
  error: string | null;
}

export interface SessionEvent {
  gameId: number;
}

export type SessionErrorKind =
  | "usage"
  | "core"
  | "rom"
  | "runtime"
  | "graphics"
  | "netplay"
  | "crashed";

export interface SessionEndedEvent {
  gameId: number;
  error: { kind: SessionErrorKind; message: string; detail: string } | null;
}

/** Seat in an online room (runner spelling). */
export type NetplayRole = "host" | "player" | "spectator";

/** One waiting-room line (field names as the runner sends them). */
export interface NetplayRosterEntry {
  nick: string;
  role: NetplayRole;
  /** Lobby round trip to the host; null on the host's own line. */
  ping_ms: number | null;
  relayed: boolean | null;
}

export type NetplayEndReason =
  | { kind: "HostLeft" }
  | { kind: "Ineligible"; reason: string }
  | { kind: "Refused"; mismatches: string[] }
  | { kind: "Quit" }
  | { kind: "Error"; message: string };

/** Runner netplay events (`ipc_protocol::NetplayEvent`); never a code, token or address. */
export type NetplayEvent =
  | { event: "Lobby"; role: NetplayRole; roster: NetplayRosterEntry[]; experimental: boolean }
  | { event: "Syncing"; percent: number }
  | { event: "Started"; players: number; input_delay: number }
  | { event: "Stats"; ping_ms: number | null; rollback_fps: number; relayed: boolean }
  | { event: "Desync"; frame: number }
  | { event: "PeerLeft"; nick: string }
  | { event: "Ended"; reason: NetplayEndReason };

export type NetplayEventPayload = NetplayEvent & { gameId: number };
