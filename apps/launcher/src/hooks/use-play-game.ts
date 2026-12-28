// The one Play path (Home hero, Library cards, Detail header): asks the backend for the
// game's resume point, then launches fresh, continues, or opens the Resume dialog.
// The state + dialog live in `ResumeFlowProvider` (shell level); this file holds the
// decision rule and the context the pages read.
import { createContext, useContext } from "react";
import type { ResumeInfo } from "../api/tauri-commands-gameplay";
import type { NetplayHostOptions } from "./use-netplay-play";

/** What Play does with a game's resume info. */
export type ResumeDecision = "fresh" | "continue" | "ask";

/** What the cores of the game's system have to do with that. */
export interface CoreFacts {
  /** This device has more than one core for the system. */
  canChoose: boolean;
  /** Another core has kept save states of the game. */
  otherStates: boolean;
}

/** `never` → fresh; `always` without warnings → continue; otherwise ask (warnings force a
 *  conscious choice even in `always`). Without a resume point there is nothing to ask but the
 *  core: in `ask`, or when the progress may be in another core's states. */
export function resumeDecision(info: ResumeInfo, cores: CoreFacts): ResumeDecision {
  if (info.mode === "never" || info.hardcore) return "fresh";
  if (!info.available) return cores.canChoose && (info.mode === "ask" || cores.otherStates) ? "ask" : "fresh";
  if (info.mode === "always" && info.warnings.length === 0) return "continue";
  return "ask";
}

/** Starts the Play flow for a game (fire-and-forget; errors surface as toasts);
 *  `online` hosts a Play online room with the chosen save instead. `coreChosen`: Play goes on
 *  after a missing file was added, so it does not ask for the core again. */
export type PlayGame = (gameId: number, online?: NetplayHostOptions, coreChosen?: boolean) => void;

export const PlayGameContext = createContext<PlayGame>(() => {});

/** Play with the resume rules (`resume.mode`); needs `ResumeFlowProvider` above. */
export function usePlayGame(): PlayGame {
  return useContext(PlayGameContext);
}
