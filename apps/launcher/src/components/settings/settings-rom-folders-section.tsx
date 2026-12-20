import { isMobile } from "../../lib/platform-flags";
import { AddFolderButton } from "../add-folder-button";
import { LastScanProblemsLink } from "../scan-problems-dialog";
import { useLibraryFolders, useRemoveLibraryFolder, useScanProgress, useSetupState, useStartScan } from "../../hooks/use-library-queries";
import { romFolderLabel } from "../../lib/rom-folder-label";
import { SettingsButton } from "./settings-button";
import { SettingsZipScan } from "./settings-zip-scan";

/** Settings → ROM folders: folder list with Remove, ZIP scan, last scan problems, Add / Rescan. */
export function SettingsRomFoldersSection() {
  const { data: setup } = useSetupState();
  const { data: folders = [] } = useLibraryFolders();
  const { data: scan } = useScanProgress();
  const removeFolder = useRemoveLibraryFolder();
  const startScan = useStartScan();

  return (
    <>
      <ul className="m-0 flex list-none flex-col gap-2 p-0">
        {folders.map((folder) => {
          const label = isMobile(setup) ? romFolderLabel(folder.path) : folder.path;
          return (
            <li key={folder.id} className="flex items-center gap-3 rounded-control bg-surface-raised px-4 py-2 text-sm phone:settings-inline-action">
              <span className="flex-1 break-all phone:wrap-anywhere phone:break-normal">{label}</span>
              <SettingsButton size="sm" onClick={() => removeFolder.mutate(folder.id)} aria-label={`Remove ${label}`}>
                Remove
              </SettingsButton>
            </li>
          );
        })}
      </ul>
      <p className="m-0 text-xs text-muted">Removing a folder hides its games; play history comes back if you add it again.</p>
      {!isMobile(setup) && <SettingsZipScan />}
      <LastScanProblemsLink />
      <div className="flex flex-wrap gap-3 phone:settings-action-pair">
        <AddFolderButton />
        <SettingsButton onClick={() => startScan.mutate()} disabled={Boolean(scan)}>
          {scan ? "Scanning…" : "Rescan library"}
        </SettingsButton>
      </div>
    </>
  );
}
