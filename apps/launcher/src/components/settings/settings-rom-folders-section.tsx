import { AddFolderButton } from "../add-folder-button";
import { LastScanProblemsLink } from "../scan-problems-dialog";
import { useLibraryFolders, useRemoveLibraryFolder, useScanProgress, useStartScan } from "../../hooks/use-library-queries";
import { SettingsButton } from "./settings-button";
import { SettingsZipScan } from "./settings-zip-scan";

/** Settings → ROM folders: folder list with Remove, ZIP scan, last scan problems, Add / Rescan. */
export function SettingsRomFoldersSection() {
  const { data: folders = [] } = useLibraryFolders();
  const { data: scan } = useScanProgress();
  const removeFolder = useRemoveLibraryFolder();
  const startScan = useStartScan();

  return (
    <>
      <ul className="m-0 flex list-none flex-col gap-2 p-0">
        {folders.map((folder) => (
          <li key={folder.id} className="flex items-center gap-3 rounded-control bg-surface-raised px-4 py-2 text-sm">
            <span className="flex-1 break-all">{folder.path}</span>
            <SettingsButton size="sm" onClick={() => removeFolder.mutate(folder.id)} aria-label={`Remove ${folder.path}`}>
              Remove
            </SettingsButton>
          </li>
        ))}
      </ul>
      <p className="m-0 text-xs text-muted">Removing a folder hides its games; play history comes back if you add it again.</p>
      <SettingsZipScan />
      <LastScanProblemsLink />
      <div className="flex flex-wrap gap-3">
        <AddFolderButton />
        <SettingsButton onClick={() => startScan.mutate()} disabled={Boolean(scan)}>
          {scan ? "Scanning…" : "Rescan library"}
        </SettingsButton>
      </div>
    </>
  );
}
