// Settings page categories: which sections each category holds, filtered by the build's
// capabilities. Pure (no imports) so `node --test` runs it directly.

export const SETTINGS_CATEGORY_IDS = ["library", "gameplay", "online", "app"] as const;
export type SettingsCategoryId = (typeof SETTINGS_CATEGORY_IDS)[number];

export type SettingsSectionId =
  | "rom-folders"
  | "artwork"
  | "cores"
  | "bios"
  | "gameplay-defaults"
  | "graphics"
  | "controls"
  | "touch-controls"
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

/** Categories in order, sections filtered by capability, empty categories dropped.
 *  `noCoreChoice`: known to have one core for every system. */
export function settingsCategories(
  caps: SettingsCapabilities,
  mobile = false,
  noCoreChoice = false,
): SettingsCategory[] {
  // Without core downloads (mobile, web) the "cores" section only has the core per system,
  // so it goes when there is nothing to choose. Mobile has its own game activity.
  // The BIOS importer also needs filesystem paths, while mobile pickers return document URIs.
  const all: { id: SettingsCategoryId; label: string; sections: [SettingsSectionId, boolean][] }[] = [
    { id: "library", label: "Library", sections: [["rom-folders", true], ["artwork", true]] },
    {
      id: "gameplay",
      label: "Gameplay",
      sections: [
        ["gameplay-defaults", !mobile],
        ["controls", !mobile],
        ["touch-controls", mobile],
        // Elsewhere a row of the defaults.
        ["graphics", mobile],
        ["cores", (!mobile && caps.coreDownload) || !noCoreChoice],
        ["bios", !mobile],
      ],
    },
    {
      id: "online",
      label: "Online",
      sections: [["achievements", caps.achievements], ["cloud-saves", caps.cloudSaves], ["netplay", !mobile && caps.netplay]],
    },
    { id: "app", label: "App", sections: [["data-folder", !mobile], ["updates", !mobile && caps.updateCheck], ["about", true]] },
  ];
  return all
    .map(({ id, label, sections }) => ({ id, label, sections: sections.filter(([, on]) => on).map(([s]) => s) }))
    .filter((category) => category.sections.length > 0);
}

/** The sections of a category; one that a link asks for comes first, as the page is long. */
export function orderedSections(category: SettingsCategory | undefined, first?: SettingsSectionId): SettingsSectionId[] {
  const sections = category?.sections ?? [];
  if (!first || !sections.includes(first)) return sections;
  return [first, ...sections.filter((id) => id !== first)];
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
