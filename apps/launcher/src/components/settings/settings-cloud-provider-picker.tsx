import { isMobile } from "../../lib/platform-flags";
import { useState } from "react";
import { LocalFolderPicker } from "./settings-cloud-local-folder-picker";
import { errorMessage } from "../../api/tauri-commands";
import { cloudCommands, type CloudProviderId, type CloudStatus } from "../../api/tauri-commands-cloud";
import { useAccountSwitch, useSetupBusy } from "../../hooks/use-account-switch";
import { useCloudSignIn, useCloudSignOut } from "../../hooks/use-cloud-queries";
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

const ORDER: CloudProviderId[] = ["off", "google_drive", "local_folder"];

/** Sign out before switching between Google Drive and a local folder. */
export function SettingsCloudProviderPicker({ status }: { status: CloudStatus }) {
  const { data: setup } = useSetupState();
  const [choice, setChoice] = useState<CloudProviderId>(ORDER.includes(status.provider) ? status.provider : "off");
  const locked = status.signedIn;
  const busy = useSetupBusy();
  const options = status.googleDriveAvailable === false && !locked
    ? ORDER.filter((id) => id !== "google_drive")
    : ORDER;
  const selected = locked ? status.provider : options.includes(choice) ? choice : "off";
  // "Sign in again" banner already offers the fix for the configured provider.
  const showSetup = !locked && !(status.needsSignIn && selected === status.provider);

  return (
    <div className="flex flex-col gap-3">
      <SettingRow controlId="cloud-provider" label="Sync saves with" className="phone:grid phone:gap-2 phone:pb-0">
        <select
          id="cloud-provider"
          value={selected}
          disabled={locked || busy}
          onChange={(e) => setChoice(e.target.value as CloudProviderId)}
          className="h-11 max-w-full rounded-control border border-border-strong bg-surface-raised px-3 font-body text-sm text-text disabled:opacity-60"
        >
          {options.map((id) => (
            <option key={id} value={id}>
              {CLOUD_PROVIDER_NAMES[id]}
            </option>
          ))}
        </select>
      </SettingRow>
      {locked && <p className="m-0 text-xs text-muted">{isMobile(setup) && selected === "local_folder" ? "Turn off sync to choose another provider." : "Sign out to choose another provider."}</p>}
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
  const turnOff = useAccountSwitch(signOut.reset);
  const { data: setup } = useSetupState();
  const [confirm, setConfirm] = useState(false);
  return (
    <>
      <SettingsButton onClick={() => setConfirm(true)} disabled={!setup || signOut.isPending || turnOff.pending} className="w-fit phone:w-full">
        Turn off cloud saves
      </SettingsButton>
      {confirm && (
        <ConfirmDialog
          title={`Stop syncing with ${CLOUD_PROVIDER_NAMES[status.provider]}?`}
          confirmLabel="Turn off"
          onConfirm={() => isMobile(setup) ? turnOff.run(() => signOut.mutateAsync()) : signOut.mutate()}
          onClose={() => setConfirm(false)}
        >
          {isMobile(setup)
            ? "Saves stay on this device and in your sync destination."
            : "Saves stay in your cloud and on this device. Cloud saves stop syncing until you sign in again."}
        </ConfirmDialog>
      )}
    </>
  );
}

/** Browser sign-in; while waiting: "Finish signing in in your browser" + Cancel. */
export function SignInButton({ provider, label = "Sign in" }: { provider: CloudProviderId; label?: string }) {
  const signIn = useCloudSignIn();
  const accountSwitch = useAccountSwitch(signIn.reset);
  const { data: setup } = useSetupState();
  if (signIn.isPending) {
    return (
      <div role="status" className="flex flex-wrap items-center gap-3 text-sm text-text-soft">
        <span aria-hidden="true" className="size-4 animate-spin rounded-full border-2 border-accent border-t-transparent" />
        {isMobile(setup) ? "Finish signing in with Google" : "Finish signing in in your browser"}
        {!isMobile(setup) && <SettingsButton onClick={() => void cloudCommands.cancelSignIn()} className="w-fit">
          Cancel
        </SettingsButton>}
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      <SettingsButton variant="primary" disabled={!setup || accountSwitch.pending}
        onClick={() => isMobile(setup) ? accountSwitch.run(() => signIn.mutateAsync(provider)) : signIn.mutate(provider)} className="w-fit phone:w-full">
        {label} with {CLOUD_PROVIDER_NAMES[provider]}
      </SettingsButton>
      {signIn.isError && !accountSwitch.dialog && (
        <p role="alert" className="m-0 text-sm text-warning">
          {errorMessage(signIn.error)}
        </p>
      )}
      {accountSwitch.dialog && (
        <ConfirmDialog title="Switch Google Drive account?" confirmLabel="Switch account"
          {...accountSwitch.dialog}>
          {errorMessage(signIn.error)} Saves on this device may upload to that account. Existing cloud saves stay in their accounts.
        </ConfirmDialog>
      )}
    </div>
  );
}
