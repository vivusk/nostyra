import { useState } from "react";
import { open } from "../../backend";
import { errorMessage } from "../../api/tauri-commands";
import { cloudCommands, type CloudProviderId, type CloudStatus } from "../../api/tauri-commands-cloud";
import { useCloudConfirmAndroidAccount, useCloudSignIn, useCloudSignOut, useSetCloudLocalFolder } from "../../hooks/use-cloud-queries";
import { useSetupState } from "../../hooks/use-library-queries";
import { ConfirmDialog } from "../confirm-dialog";
import { SettingRow } from "./setting-row";
import { SettingsButton } from "./settings-button";

export const CLOUD_PROVIDER_NAMES: Record<CloudProviderId, string> = {
  off: "Off",
  google_drive: "Google Drive",
  onedrive: "OneDrive",
  dropbox: "Dropbox",
  local_folder: "Local folder",
};

const ORDER: CloudProviderId[] = ["off", "google_drive", "onedrive", "dropbox", "local_folder"];

/** Provider select + what the choice needs: the folder picker (Local folder) or the
 *  browser sign-in with its waiting state and Cancel (Google Drive / OneDrive /
 *  Dropbox; "not available in this version yet" until their providers ship).
 *  Locked while signed in: Sign out first to switch. */
export function SettingsCloudProviderPicker({ status }: { status: CloudStatus }) {
  const { data: setup } = useSetupState();
  const [choice, setChoice] = useState<CloudProviderId>(status.provider);
  const locked = status.signedIn;
  const selected = locked ? status.provider : choice;
  // "Sign in again" banner already offers the fix for the configured provider.
  const showSetup = !locked && !(status.needsSignIn && selected === status.provider);

  return (
    <div className="flex flex-col gap-3">
      <SettingRow controlId="cloud-provider" label="Sync saves with" className="phone:grid phone:gap-2 phone:pb-0">
        <select
          id="cloud-provider"
          value={selected}
          disabled={locked}
          onChange={(e) => setChoice(e.target.value as CloudProviderId)}
          className="h-11 max-w-full rounded-control border border-border-strong bg-surface-raised px-3 font-body text-sm text-text disabled:opacity-60"
        >
          {ORDER.filter((id) => !setup?.android || id === "off" || id === "google_drive").map((id) => (
            <option key={id} value={id}>
              {CLOUD_PROVIDER_NAMES[id]}
            </option>
          ))}
        </select>
      </SettingRow>
      {locked && <p className="m-0 text-xs text-muted">Sign out to choose another provider.</p>}
      {showSetup && selected === "local_folder" && <LocalFolderPicker current={status.localFolder} />}
      {showSetup && selected !== "off" && selected !== "local_folder" && <SignInButton provider={selected} />}
      {!locked && selected === "off" && status.provider !== "off" && <TurnOffButton status={status} />}
    </div>
  );
}

/** "Off" chosen while a provider is still configured but not signed in (needs sign-in):
 *  clears it like Sign out, so the "Cloud saves paused" banner goes away. */
function TurnOffButton({ status }: { status: CloudStatus }) {
  const signOut = useCloudSignOut();
  const [confirm, setConfirm] = useState(false);
  return (
    <>
      <SettingsButton onClick={() => setConfirm(true)} disabled={signOut.isPending} className="w-fit phone:w-full">
        Turn off cloud saves
      </SettingsButton>
      {confirm && (
        <ConfirmDialog
          title={`Stop syncing with ${CLOUD_PROVIDER_NAMES[status.provider]}?`}
          confirmLabel="Turn off"
          onConfirm={() => signOut.mutate()}
          onClose={() => setConfirm(false)}
        >
          Saves stay in your cloud and on this PC. Cloud saves stop syncing until you sign in again.
        </ConfirmDialog>
      )}
    </>
  );
}

/** Local folder: current folder + picker; the backend checks it (exists, writable,
 *  outside the data folder) and says why it refuses. */
export function LocalFolderPicker({ current, label = "Choose folder…" }: { current: string; label?: string }) {
  const setFolder = useSetCloudLocalFolder();
  const pick = async () => {
    const path = await open({ directory: true, multiple: false, title: "Choose the cloud saves folder", defaultPath: current || undefined });
    if (typeof path === "string") setFolder.mutate(path);
  };
  return (
    <div className="flex flex-col gap-2">
      {current && <p className="m-0 break-all text-sm text-text-soft">Folder: {current}</p>}
      <SettingsButton variant="primary" onClick={() => void pick()} disabled={setFolder.isPending} className="w-fit">
        {setFolder.isPending ? "Checking the folder…" : label}
      </SettingsButton>
      <p className="m-0 text-xs text-muted">
        Use a folder your Drive / OneDrive / Dropbox app syncs; keep its files available offline.
      </p>
    </div>
  );
}

/** Browser sign-in; while waiting: "Finish signing in in your browser" + Cancel. */
export function SignInButton({ provider, label = "Sign in" }: { provider: CloudProviderId; label?: string }) {
  const signIn = useCloudSignIn();
  const confirmAccount = useCloudConfirmAndroidAccount();
  const { data: setup } = useSetupState();
  const needsConfirmation = typeof signIn.error === "object" && signIn.error !== null && "kind" in signIn.error && signIn.error.kind === "cloud_account_confirmation";
  if (signIn.isPending) {
    return (
      <div role="status" className="flex flex-wrap items-center gap-3 text-sm text-text-soft">
        <span aria-hidden="true" className="size-4 animate-spin rounded-full border-2 border-accent border-t-transparent" />
        {setup?.android ? "Finish signing in with Google" : "Finish signing in in your browser"}
        {!setup?.android && <SettingsButton onClick={() => void cloudCommands.cancelSignIn()} className="w-fit">
          Cancel
        </SettingsButton>}
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      <SettingsButton variant="primary" onClick={() => signIn.mutate(provider)} className="w-fit phone:w-full">
        {label} with {CLOUD_PROVIDER_NAMES[provider]}
      </SettingsButton>
      {signIn.isError && (
        <p role="alert" className="m-0 text-sm text-warning">
          {errorMessage(signIn.error)}
        </p>
      )}
      {needsConfirmation && (
        <ConfirmDialog title="Switch Google Drive account?" confirmLabel="Switch account"
          onConfirm={() => { confirmAccount.mutate(); signIn.reset(); }} onClose={() => signIn.reset()}>
          {errorMessage(signIn.error)} Saves on this device may upload to that account. Existing cloud saves stay in their accounts.
        </ConfirmDialog>
      )}
    </div>
  );
}
