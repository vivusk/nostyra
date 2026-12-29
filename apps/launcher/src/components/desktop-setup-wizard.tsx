import { useEffect, useRef, useState } from "react";
import { CLOUD_FOLDER_WARNING, dataFolderCommands } from "../api/tauri-commands-data-folder";
import { commands, errorMessage, type DesktopSetup } from "../api/tauri-commands";
import { open } from "../backend";
import { useAddLibraryFolder } from "../hooks/use-library-queries";
import { AddFolderButton } from "./add-folder-button";
import { ChangeRomFolderButton } from "./change-rom-folder-button";
import { SettingsButton } from "./settings/settings-button";

interface Props {
  root: string;
  paths: DesktopSetup;
  onSkip?: () => void;
}

/** Switching roots restarts the launcher. The new root's database decides the next step. */
export function DesktopSetupWizard({ root, paths, onSkip }: Props) {
  const [romStep, setRomStep] = useState(paths.dataChosen);
  const [selected, setSelected] = useState(root);
  const [cloudFolder, setCloudFolder] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const missing = paths.unavailable[0];
  const switching = selected !== root;
  const { mutate: addFolder } = useAddLibraryFolder();
  const askedInstaller = useRef(false);

  // The ROM folder chosen in the Windows installer: added once, as if picked here.
  useEffect(() => {
    if (!romStep || missing || askedInstaller.current) return;
    askedInstaller.current = true;
    commands.takeInstallerRomFolder().then(
      (path) => {
        if (path) addFolder(path);
      },
      () => {}, // The user picks the folder below, as without an installer.
    );
  }, [romStep, missing, addFolder]);

  async function browse() {
    setBusy(true);
    setError("");
    try {
      const path = await open({ directory: true, multiple: false, title: "Choose your data folder" });
      if (typeof path !== "string") return;
      // A folder that cannot be used rejects here and keeps the earlier selection.
      const check = path === root ? null : await dataFolderCommands.checkDataFolder(path);
      setSelected(path);
      setCloudFolder(check?.cloudFolder ?? false);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  async function proceed() {
    if (!switching) {
      setRomStep(true);
      return;
    }
    setBusy(true);
    setError("");
    try {
      // Never migrate the empty first-run database over an existing library.
      await dataFolderCommands.changeDataFolder(selected, false, false);
    } catch (err) {
      setError(errorMessage(err));
      setBusy(false);
    }
  }

  return (
    <section className="flex flex-col gap-4 rounded-card border border-border bg-surface p-6">
      <div className="flex gap-2 text-sm font-bold">
        <span className={romStep ? "text-muted" : "text-link"}>1. Data folder</span>
        <span aria-hidden className="text-muted">→</span>
        <span className={romStep ? "text-link" : "text-muted"}>2. ROM folder</span>
      </div>
      {!romStep ? (
        <>
          <h2 className="m-0 font-display text-xl font-semibold">Choose your data folder</h2>
          <p className="m-0 text-sm text-text-soft">
            Keep the suggested folder or choose the folder containing nostyra.db to reuse your
            library, artwork, saves and settings.
          </p>
          <div className="flex items-center gap-3 rounded-control bg-surface-raised p-3">
            <span className="min-w-0 flex-1 break-all text-sm">{selected}</span>
            <SettingsButton size="sm" disabled={busy} onClick={browse}>Browse…</SettingsButton>
          </div>
          {cloudFolder && <p role="alert" className="m-0 text-sm text-danger">{CLOUD_FOLDER_WARNING}</p>}
          {switching && <p className="m-0 text-sm text-muted">Nostyra will restart and check your saved ROM folders.</p>}
          {error && <p role="alert" className="m-0 break-words text-sm">{error}</p>}
          <div className="flex justify-end gap-3">
            {switching && <SettingsButton disabled={busy} onClick={() => {
              setSelected(root);
              setCloudFolder(false);
              setError("");
            }}>Reset</SettingsButton>}
            <SettingsButton variant="primary" disabled={busy} onClick={proceed}>
              {switching ? "Use folder and restart" : "Continue"}
            </SettingsButton>
          </div>
        </>
      ) : (
        <>
          <h2 className="m-0 font-display text-xl font-semibold">
            {missing ? "Reconnect your ROM folder" : "Choose your ROM folder"}
          </h2>
          <p className="m-0 break-all text-sm text-muted">Data folder: {root}</p>
          {missing ? (
            <>
              <p className="m-0 break-all text-sm text-text-soft">
                Nostyra can’t read <b>{missing.path}</b>. Reconnect the drive and select the folder
                again, or choose its new location.
              </p>
              <div className="flex flex-wrap items-center gap-3">
                <ChangeRomFolderButton current={[missing]} />
                <SettingsButton size="sm" onClick={onSkip}>Skip for now</SettingsButton>
              </div>
            </>
          ) : (
            <p className="m-0 text-sm text-text-soft">
              Nostyra scans this folder and its subfolders for games. Use ROMs you own.
            </p>
          )}
          <div className="flex justify-between gap-3">
            <SettingsButton onClick={() => setRomStep(false)}>Back</SettingsButton>
            {!missing && <AddFolderButton label="Choose ROM folder" />}
          </div>
        </>
      )}
    </section>
  );
}
