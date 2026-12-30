// App routes: state-based (no URL bar, five pages), with a back stack for Detail and What's New.
import type { GameFilter, GameSort } from "../api/tauri-commands";
import type { SettingsCategoryId, SettingsSectionId } from "../lib/settings-categories";

export type Route =
  | { page: "home" }
  /** `focusSearch`: arrived by typing in the Home search box (focus the Library search). */
  | { page: "library"; focusSearch?: boolean }
  | { page: "detail"; gameId: number }
  /** `entryId`: one change, opened from the list. */
  | { page: "whats-new"; entryId?: string }
  /** Deep link "/settings/<category>" is this route (the app has no URL). No `category` →
   *  the last category opened (see `settings-category-memory.ts`). `section`: the one to show first. */
  | { page: "settings"; category?: SettingsCategoryId; section?: SettingsSectionId };

export type RootPage = Exclude<Route["page"], "detail">;

/** Opened on top of the page before it (Back returns there), not from the sidebar. */
export function isOnTop(route: Route): boolean {
  return route.page === "detail" || (route.page === "whats-new" && route.entryId !== undefined);
}

/** Library controls + scroll offset, kept across navigation so Back restores them. */
export interface LibraryViewState {
  search: string;
  sort: GameSort;
  filter: GameFilter;
  /** Empty = all genres. */
  genre: string;
  /** Platform id; empty = all systems. */
  system: string;
  scrollOffset: number;
}

export const DEFAULT_LIBRARY_VIEW: LibraryViewState = {
  search: "",
  sort: "recently-played",
  filter: "all",
  genre: "",
  system: "",
  scrollOffset: 0,
};
