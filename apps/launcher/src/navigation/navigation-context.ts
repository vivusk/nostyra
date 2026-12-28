// Navigation context + hooks (provider in navigation-provider.tsx).
import { createContext, useContext, type RefObject } from "react";
import type { LibraryViewState, RootPage, Route } from "./route-types";

export interface NavigationValue {
  route: Route;
  /** Previous route (Detail's back pill says "Home" or "Library"). */
  previous: Route | null;
  canGoBack: boolean;
  /** Sidebar pages replace the stack root; Detail and a What's New entry go on top. */
  navigate: (route: Route) => void;
  back: () => void;
  library: LibraryViewState;
  updateLibrary: (patch: Partial<LibraryViewState>) => void;
  /** The scrolling `<main>` (virtual grid scroll element, scroll restore). */
  scrollRef: RefObject<HTMLElement | null>;
}

export const NavigationContext = createContext<NavigationValue | null>(null);

export function useNavigation(): NavigationValue {
  const value = useContext(NavigationContext);
  if (!value) throw new Error("useNavigation outside NavigationProvider");
  return value;
}

const PAGE_NAMES: Record<Route["page"], string> = {
  home: "Home",
  library: "Library",
  detail: "Game",
  "whats-new": "What's New",
  settings: "Settings",
};

/** Label of the back pill: the page that Back returns to. */
export function backLabelOf(previous: Route | null): string {
  return PAGE_NAMES[previous?.page ?? "home"];
}

/** Root page a route belongs to (Detail highlights nothing in the sidebar). */
export function rootPageOf(route: Route): RootPage | null {
  return route.page === "detail" ? null : route.page;
}
