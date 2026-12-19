import { open } from "../../backend";
import { useState } from "react";
import { errorMessage } from "../../api/tauri-commands";
import { dataFolderCommands, type DataFolderCheck } from "../../api/tauri-commands-data-folder";
import { useSetupState } from "../../hooks/use-library-queries";
import { isInsideAppData } from "../../lib/data-folder-location";
import { useErrorToast } from "../error-toast";
import { DataFolderChangeDialog } from "./data-folder-change-dialog";
import { SettingsButton } from "./settings-button";

/** Settings → Data folder: the current path and Change… (pick → check → confirm dialog). */
export function SettingsDataFolderSection() {
  const { data: setup } = useSetupState();
  const { showError } = useErrorToast();
  const [picked, setPicked] = useState<{ path: string; check: DataFolderCheck } | null>(null);
  // Anything using the data folder blocks the change (the backend checks again).
  const busy = Boolean(setup?.activeGameId != null || setup?.scanning || setup?.artworkFetching || setup?.coreDownloading);
  const canChange = setup?.dataFolderChangeSupported !== false;

  const pick = async () => {
    const path = await open({ directory: true, multiple: false, title: "Choose a data folder" });
    if (typeof path !== "string") return;
    try {
      setPicked({ path, check: await dataFolderCommands.checkDataFolder(path) });
    } catch (err) {
      showError("Cannot use that folder", errorMessage(err));
    }
  };

  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <p className="m-0 min-w-0 flex-1 text-sm break-all text-text-soft">{setup?.dataRoot}</p>
        <SettingsButton size="md" onClick={() => void pick()} disabled={busy || !canChange} className="shrink-0">
          Change…
        </SettingsButton>
      </div>
      <p className="m-0 text-xs text-muted">
        Library database, cores, saves and save states live here.
        {!canChange && " The data folder is managed by Android."}
        {busy && " Wait for the running game, scan or download to finish to change it."}
      </p>
      {setup?.dataRoot && isInsideAppData(setup.dataRoot) && (
        <p className="m-0 text-xs text-muted">
          To share saves with Nostyra Online, move this folder outside AppData (e.g. Documents\Nostyra).
        </p>
      )}
      {picked && <DataFolderChangeDialog path={picked.path} check={picked.check} onClose={() => setPicked(null)} />}
    </>
  );
}
