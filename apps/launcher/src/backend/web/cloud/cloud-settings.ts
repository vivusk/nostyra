// The cloud settings of this browser, in the web library DB. They are not in the config files
// of the Data folder: the desktop app may use the same folder and has settings of its own.
import { getSetting, setSetting } from "../db/settings-queries";

const SETTING = "web_cloud";

export interface CloudSettings {
  provider: "off" | "local_folder";
  syncStates: boolean;
  syncOnStart: boolean;
}

const DEFAULTS: CloudSettings = { provider: "off", syncStates: true, syncOnStart: true };

export async function cloudSettings(): Promise<CloudSettings> {
  try {
    return { ...DEFAULTS, ...(JSON.parse((await getSetting(SETTING)) ?? "{}") as Partial<CloudSettings>) };
  } catch {
    return DEFAULTS;
  }
}

export async function changeCloudSettings(change: Partial<CloudSettings>): Promise<void> {
  await setSetting(SETTING, JSON.stringify({ ...(await cloudSettings()), ...change }));
}

const TOGGLES: Record<string, keyof CloudSettings> = {
  "cloud.sync_states": "syncStates",
  "cloud.sync_on_start": "syncOnStart",
};

/** Settings writes the cloud switches like any other key; true when `key` was one of them. */
export async function setCloudToggle(key: string, value: unknown): Promise<boolean> {
  const field = TOGGLES[key];
  if (!field) return false;
  await changeCloudSettings({ [field]: value === true });
  return true;
}
