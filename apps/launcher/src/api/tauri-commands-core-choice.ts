// Typed wrappers for the core choice commands: which core plays each system and the
// states other cores have kept (src-tauri/src/commands/{core_choice_commands,other_core_states}.rs).
import { invoke } from "../backend";

/** One core a system can use. */
export interface CoreOption {
  coreId: string;
  displayName: string;
  isDefault: boolean;
  experimental: boolean;
  /** May be chosen on this device (a core not downloaded yet may). */
  available: boolean;
}

/** The core choice of one system. */
export interface SystemCoreChoice {
  systemId: string;
  systemName: string;
  /** The stored id as it is; null = never chosen. */
  storedCoreId: string | null;
  /** The core that plays the system now. */
  effectiveCoreId: string;
  /** The stored core when it cannot be used here (the default core plays). `displayName`
   *  is the id again for a core this version does not know. */
  unavailable: { id: string; displayName: string } | null;
  /** Nostyra's own core first: it plays by default. */
  options: CoreOption[];
}

/** Why a chosen core cannot be used. */
export type CoreFallbackReason = "unknown" | "not-for-system" | "file-missing";

/** Game detail: the chosen core that cannot be used here (`coreName` plays instead). */
export interface CoreFallback {
  wantedId: string;
  /** Null for a core this version does not know. */
  wantedName: string | null;
  reason: CoreFallbackReason;
}

/** States another core of the game's system has saved (`count` includes the resume point). */
export interface OtherCoreStates {
  coreName: string;
  count: number;
}

export const coreChoiceCommands = {
  /** Systems with a choice of cores, in display order. */
  getCoreChoices: () => invoke<SystemCoreChoice[]>("get_core_choices"),
  /** Counts from the next Play; "back to default" sends the default core's id. */
  setCoreChoice: (systemId: string, coreId: string) => invoke<void>("set_core_choice", { systemId, coreId }),
  getOtherCoreStates: (gameId: number) => invoke<OtherCoreStates[]>("get_other_core_states", { gameId }),
};
