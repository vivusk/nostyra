import { SettingsAndroidLicences } from "./settings-android-licences";
import { capabilities } from "../../backend";
import { useSetupState } from "../../hooks/use-library-queries";
import { WebLicencesLink } from "../web-licences-link";
import { SettingsLogsRow } from "./settings-logs-row";

/** Settings → About: data / artwork attribution, web licences, logs / bug report (desktop). */
export function SettingsAboutSection() {
  const { data: setup } = useSetupState();
  return (
    <>
      <p className="m-0 text-sm text-text-soft">
        Game data: libretro-database / No-Intro, CC-BY-SA-4.0. Metadata: libretro-database
        (CC-BY-SA-4.0). Artwork: libretro-thumbnails, downloaded per game into a local cache.
        Nostyra does not ship or download games.
      </p>
      <WebLicencesLink className="self-start" />
      {setup?.android && <SettingsAndroidLicences />}
      {capabilities.logs && !setup?.android && <SettingsLogsRow />}
    </>
  );
}
