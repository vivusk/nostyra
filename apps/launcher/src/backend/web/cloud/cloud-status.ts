// What Settings and the chips on a game show. The results count for this visit, as on the
// desktop, where they last as long as the app runs.
import type { CloudStatus, GameCloudStatus, SyncGameResult } from "../../../api/tauri-commands-cloud";

export class CloudResults {
  lastSyncAt: number | null = null;
  lastResult: string | null = null;
  pendingUnits = 0;
  readonly conflicts = new Set<number>();
  readonly errors = new Map<number, string>();

  /** One game was synced on its own. */
  recordGame(games: number[], result: SyncGameResult, now: number): void {
    for (const game of games) {
      this.conflicts.delete(game);
      this.errors.delete(game);
      if (result.kind === "conflict") this.conflicts.add(game);
      if (result.kind === "skipped") this.errors.set(game, result.reason);
    }
    if (result.kind === "offline") this.lastResult = "offline";
    else if (result.kind === "synced" || result.kind === "conflict") {
      this.lastSyncAt = now;
      this.lastResult = this.conflicts.size > 0 ? `conflicts: ${this.conflicts.size}` : "ok";
    }
  }

  recordPass({ isOffline, pending, problem }: { isOffline: boolean; pending: number; problem: string | null }, now: number): void {
    this.pendingUnits = pending;
    if (isOffline) this.lastResult = "offline";
    else {
      this.lastSyncAt = now;
      this.lastResult = this.conflicts.size > 0 ? `conflicts: ${this.conflicts.size}` : (problem ?? "ok");
    }
  }

  clear(): void {
    [this.lastSyncAt, this.lastResult, this.pendingUnits] = [null, null, 0];
    this.conflicts.clear();
    this.errors.clear();
  }

  chip(gameId: number): GameCloudStatus | null {
    if (this.conflicts.has(gameId)) return { state: "conflict", error: null };
    const error = this.errors.get(gameId);
    return error === undefined ? null : { state: "error", error };
  }

  view(): Pick<CloudStatus, "lastSyncAt" | "lastResult" | "pendingUnits" | "conflictGames"> {
    const { lastSyncAt, lastResult, pendingUnits } = this;
    return { lastSyncAt, lastResult, pendingUnits, conflictGames: [...this.conflicts] };
  }
}
