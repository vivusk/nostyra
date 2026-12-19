// Settings page categories: which sections each category holds, filtered by the build's
// capabilities. Pure (no imports) so `node --test` runs it directly.

export const SETTINGS_CATEGORY_IDS = ["library", "emulation", "gameplay", "online", "app"] as const;
export type SettingsCategoryId = (typeof SETTINGS_CATEGORY_IDS)[number];

export type SettingsSectionId =
  | "rom-folders"
  | "artwork"
  | "cores"
  | "bios"
  | "gameplay-defaults"
  | "controls"
  | "achievements"
  | "cloud-saves"
  | "netplay"
  | "data-folder"
  | "updates"
  | "about";

/** Structural subset of `Capabilities`. */
export interface SettingsCapabilities {
  coreDownload: boolean;
  achievements: boolean;
  cloudSaves: boolean;
  netplay: boolean;
  updateCheck: boolean;
}

export interface SettingsCategory {
  id: SettingsCategoryId;
  label: string;
  sections: SettingsSectionId[];
}

/** Categories in order, sections filtered by capability, empty categories dropped. */
export function settingsCategories(caps: SettingsCapabilities, android = false): SettingsCategory[] {
  // Android shares the Tauri backend, but uses bundled cores and its own game activity.
  // The BIOS importer also needs filesystem paths, while Android's picker returns content URIs.
  const all: { id: SettingsCategoryId; label: string; sections: [SettingsSectionId, boolean][] }[] = [
    { id: "library", label: "Library", sections: [["rom-folders", true], ["artwork", true]] },
    { id: "emulation", label: "Emulation", sections: [["cores", !android && caps.coreDownload], ["bios", !android]] },
    { id: "gameplay", label: "Gameplay", sections: [["gameplay-defaults", !android], ["controls", !android]] },
    {
      id: "online",
      label: "Online",
      sections: [["achievements", caps.achievements], ["cloud-saves", caps.cloudSaves], ["netplay", !android && caps.netplay]],
    },
    { id: "app", label: "App", sections: [["data-folder", !android], ["updates", !android && caps.updateCheck], ["about", true]] },
  ];
  return all
    .map(({ id, label, sections }) => ({ id, label, sections: sections.filter(([, on]) => on).map(([s]) => s) }))
    .filter((category) => category.sections.length > 0);
}

/** requested (if shown) → remembered (if shown) → first category. Only ids in `categories`
 *  are returned, so a stale or arbitrary string never selects what to render. */
export function resolveSettingsCategory(
  requested: string | null | undefined,
  remembered: string | null,
  categories: SettingsCategory[],
): SettingsCategoryId {
  const shown = (id: string | null | undefined) => categories.find((category) => category.id === id)?.id;
  return shown(requested) ?? shown(remembered) ?? categories[0]?.id ?? "library";
}
