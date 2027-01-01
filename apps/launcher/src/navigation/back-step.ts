// What Android's Back does in the launcher: one step at a time, and only the last one leaves the app.

export type BackStep = "menu" | "dialog" | "previous" | "home" | "leave";

interface BackState {
  menuOpen: boolean;
  dialogOpen: boolean;
  /** A page is below this one (Detail, a What's New entry). */
  canGoBack: boolean;
  atHome: boolean;
}

export function nextBackStep({ menuOpen, dialogOpen, canGoBack, atHome }: BackState): BackStep {
  if (menuOpen) return "menu";
  if (dialogOpen) return "dialog";
  if (canGoBack) return "previous";
  return atHome ? "leave" : "home";
}
