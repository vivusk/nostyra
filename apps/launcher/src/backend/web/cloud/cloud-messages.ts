// What the page and the sync module say to each other (`crates/web-cloud-sync/src/requests.rs`),
// and what travels between the page and its worker.

export interface SyncSession {
  accountId: string;
  deviceName: string;
  syncStates: boolean;
}

export type UnitRef = { kind: "game"; system: string; sha1: string; dir: string } | { kind: "coreChoices" };

export type SyncRequest =
  | { kind: "check" }
  | { kind: "changed"; session: SyncSession; units: UnitRef[] }
  | { kind: "pending"; session: SyncSession; unit: UnitRef }
  | { kind: "sync"; session: SyncSession; unit: UnitRef; beforePlay: boolean; choice: "keepLocal" | "useRemote" | null };

export interface SyncConflict {
  kind: "conflict";
  files: string[];
  localTime: number | null;
  remoteTime: number | null;
  remoteDevice: string | null;
}

export type SyncAnswer =
  | { kind: "ready" }
  | { kind: "changed"; units: number[] }
  | { kind: "pending"; pending: boolean }
  | { kind: "synced"; changedHere: boolean }
  | { kind: "offline" }
  | SyncConflict
  | { kind: "skipped"; reason: string }
  | { kind: "signIn" };

/** The folders of a request. */
export interface SyncFolders {
  data: FileSystemDirectoryHandle;
  /** The browser's own notes about what was synced with this Data folder: the desktop app
   *  may use the same Data folder and keeps its own there. */
  notes: FileSystemDirectoryHandle;
  /** Copies of saves that a sync replaced, where the desktop app keeps them. */
  backups: FileSystemDirectoryHandle;
  /** The folder to sync with. */
  cloud: FileSystemDirectoryHandle;
}

export type ToWorker = { kind: "run"; id: number; request: SyncRequest; folders: SyncFolders } | { kind: "stop" };
export type FromWorker =
  | { id: number; answer: SyncAnswer }
  /** After `stop`: files are just being put in place, and that is finished first. */
  | { applying: boolean };
