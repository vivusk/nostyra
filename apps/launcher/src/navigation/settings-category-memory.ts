// Last Settings category opened: UI state (not a setting), kept across restarts. Only the
// category id is stored. Blocked storage (private mode, policy) → read null / skip the write.
import type { SettingsCategoryId } from "../lib/settings-categories";

const KEY = "nostyra.settings.last-category";

export function readLastSettingsCategory(): string | null {
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
}

export function writeLastSettingsCategory(id: SettingsCategoryId): void {
  try {
    localStorage.setItem(KEY, id);
  } catch {
    // Storage unavailable: the page still opens on the first category next time.
  }
}
