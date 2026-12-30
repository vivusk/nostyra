import type { ComponentType } from "react";
import { capabilities } from "../../backend";
import type { SettingsSectionId } from "../../lib/settings-categories";
import { SettingsArtworkSection } from "../settings-artwork-section";
import { ControlsSection } from "./controls-section";
import { GameplayDefaultsSection, GraphicsSection } from "./gameplay-defaults-section";
import { SettingsAboutSection } from "./settings-about-section";
import { SettingsAchievementsSection } from "./settings-achievements-section";
import { SettingsBiosSection } from "./settings-bios-section";
import { SettingsCloudSavesSection } from "./settings-cloud-saves-section";
import { SettingsCoresSection } from "./settings-cores-section";
import { SettingsDataFolderSection } from "./settings-data-folder-section";
import { SettingsNetplaySection } from "./settings-netplay-section";
import { SettingsRomFoldersSection } from "./settings-rom-folders-section";
import { SettingsUpdatesSection } from "./settings-updates-section";
import { TouchControlsSection } from "./touch-controls-section";
import { WebDataFolderSection } from "./web-data-folder-section";

/** Desktop moves the data folder; web only explains where its data lives. */
function DataFolderSection() {
  return capabilities.dataFolderMove ? <SettingsDataFolderSection /> : <WebDataFolderSection />;
}

/** Card title + body for each Settings section; which ones show is `settingsCategories`. */
export const SETTINGS_SECTIONS: Record<SettingsSectionId, { title: string; Component: ComponentType }> = {
  "rom-folders": { title: "ROM folders", Component: SettingsRomFoldersSection },
  artwork: { title: "Artwork", Component: SettingsArtworkSection },
  cores: { title: "Emulator cores", Component: SettingsCoresSection },
  bios: { title: "BIOS", Component: SettingsBiosSection },
  "gameplay-defaults": { title: "Gameplay defaults", Component: GameplayDefaultsSection },
  graphics: { title: "Graphics", Component: GraphicsSection },
  controls: { title: "Controls", Component: ControlsSection },
  "touch-controls": { title: "Touch controls", Component: TouchControlsSection },
  achievements: { title: "RetroAchievements", Component: SettingsAchievementsSection },
  "cloud-saves": { title: "Cloud saves", Component: SettingsCloudSavesSection },
  netplay: { title: "Netplay", Component: SettingsNetplaySection },
  "data-folder": { title: "Data folder", Component: DataFolderSection },
  updates: { title: "Updates", Component: SettingsUpdatesSection },
  about: { title: "About", Component: SettingsAboutSection },
};
