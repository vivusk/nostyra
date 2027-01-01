// System registry commands (`system_catalog_commands.rs`): every system Nostyra
// knows, and the systems the library has games of.
import { invoke } from "../backend";

/** One registry system (labels, extensions, pad actions, core). */
export interface SystemView {
  id: string;
  displayName: string;
  shortLabel: string;
  extensions: string[];
  /** RetroPad actions its pad has, in UI order. */
  padActions: string[];
  /** The system's own button names (Mega Drive `y` → "A"); empty = RetroPad names. */
  padLabels: { action: string; label: string }[];
  coreId: string;
}

/** A system with games in the library. */
export interface LibrarySystem {
  id: string;
  displayName: string;
  shortLabel: string;
  count: number;
}

export const systemCommands = {
  getSystems: () => invoke<SystemView[]>("get_systems"),
  /** Phones and tablets: opens the editor of the system's touch controls over the launcher. */
  editMobileControls: (systemId: string) => invoke<void>("edit_mobile_controls", { systemId }),
  /** Android: puts the app in the background, as Back does on the first page of an app. */
  leaveAndroidApp: () => invoke<void>("leave_android_app"),
  getLibrarySystems: () => invoke<LibrarySystem[]>("get_library_systems"),
};

export function listAndroidLicences() {
  return invoke<string[]>("list_android_licences");
}

export function readAndroidLicence(name: string) {
  return invoke<string>("read_android_licence", { name });
}
