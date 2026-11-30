// Settings → Cores: one collapsed row per core; the download panel opens in place.
import type { CoreSetupStatus } from "../../api/tauri-commands";
import { useCoreDownloadProgress, useCoreStatus } from "../../hooks/use-game-session";
import { coreStatusSummary } from "../../lib/settings-status-summary";
import { CoreDownloadPanel } from "../core-download-panel";
import { SettingsCollapsibleRow } from "./settings-collapsible-row";

/** Same queries and download rule as `CoreDownloadPanel`, so header and panel agree. */
export function SettingsCoreRow({ core, systemNames }: { core: CoreSetupStatus; systemNames: string }) {
  const { data: status } = useCoreStatus(core.id);
  const { data: anyProgress } = useCoreDownloadProgress();
  const progress = anyProgress?.coreId === core.id ? anyProgress : null;
  const busyElsewhere = Boolean(anyProgress) && !progress;
  const downloading = Boolean(progress) || (Boolean(status?.downloading) && !busyElsewhere);
  const downloadPercent = progress?.bytesTotal ? Math.round((progress.bytesDone / progress.bytesTotal) * 100) : null;
  const summary = coreStatusSummary({
    installed: Boolean(status?.installed),
    version: status?.version ?? null,
    downloadPercent,
    downloading,
  });
  return (
    <SettingsCollapsibleRow title={core.displayName} subtitle={systemNames} status={summary}>
      <CoreDownloadPanel core={core} />
    </SettingsCollapsibleRow>
  );
}
