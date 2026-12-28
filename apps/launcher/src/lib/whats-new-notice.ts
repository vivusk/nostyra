// The notice about a new version on Home: shown until the player closes it, then not again
// before the next version. UI state (not a setting), so it stays on this device.
const KEY = "nostyra.whats-new.closed-version";

/** Closed since the start: holds where storage is blocked (private mode, policy). */
let closedNow: string | null = null;

export function isNoticeClosed(version: string): boolean {
  if (closedNow === version) return true;
  try {
    return localStorage.getItem(KEY) === version;
  } catch {
    return false;
  }
}

export function closeNotice(version: string): void {
  closedNow = version;
  try {
    localStorage.setItem(KEY, version);
  } catch {
    // Storage unavailable: the notice is back after a restart.
  }
}
