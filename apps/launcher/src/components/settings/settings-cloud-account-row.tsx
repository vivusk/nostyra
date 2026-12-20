import { isMobile } from "../../lib/platform-flags";
import { useAccountSwitch } from "../../hooks/use-account-switch";
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import type { CloudStatus, CloudToggleKey } from "../../api/tauri-commands-cloud";
import { queryKeys } from "../../api/query-keys";
import { useCloudPassProgress, useCloudSignOut, useCloudSyncNow, useSetCloudToggle } from "../../hooks/use-cloud-queries";
import { useSetupState } from "../../hooks/use-library-queries";
import { relativeTimeInSentence } from "../../lib/relative-time";
import { ConfirmDialog } from "../confirm-dialog";
import { CLOUD_PROVIDER_NAMES } from "./settings-cloud-provider-picker";
import { SettingsButton } from "./settings-button";
import { SettingsToggle } from "./settings-toggle";

const TOGGLES: { key: CloudToggleKey; field: "syncStates" | "syncOnStart"; label: string; help: string }[] = [
  { key: "cloud.sync_states", field: "syncStates", label: "Also sync save states", help: "Slots and the resume point; battery saves always sync" },
  { key: "cloud.sync_on_start", field: "syncOnStart", label: "Sync when Nostyra starts", help: "In the background; games never wait for it" },
];

/** Readable last-result line ("ok", "offline", "conflicts: 2", …). */
function resultText(result: string | null): string | null {
  if (!result || result === "ok") return null;
  if (result === "offline") return "cloud unreachable, will retry";
  if (result === "busy") return "another sync was running";
  if (result === "waiting for sync app") return "waiting for your sync app to finish copying";
  return result;
}

/** Signed in: account, last sync + result, Sync now (pass progress), the toggles,
 *  Sign out (confirm: saves stay in the cloud and on this device). */
export function SettingsCloudAccountRow({ status }: { status: CloudStatus }) {
  const { data: setup } = useSetupState();
  const queryClient = useQueryClient();
  const syncNow = useCloudSyncNow();
  const signOut = useCloudSignOut();
  const turnOff = useAccountSwitch(signOut.reset);
  const setToggle = useSetCloudToggle();
  const progress = useCloudPassProgress();
  const [confirmSignOut, setConfirmSignOut] = useState(false);
  const syncing = status.syncing || syncNow.isPending || progress !== null;
  const folder = status.provider === "local_folder";
  const mobileFolder = folder && isMobile(setup);
  const account = folder && setup && !isMobile(setup)
    ? status.localFolder
    : status.accountLabel ?? CLOUD_PROVIDER_NAMES[status.provider];
  const result = resultText(status.lastResult);
  const conflicts = status.conflictGames;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-3 rounded-control bg-surface-raised px-4 py-2 text-sm phone:settings-inline-action">
        <span className="flex-1 break-all phone:min-w-0 phone:wrap-anywhere phone:break-normal">
          <span className="phone:block phone:text-xs phone:text-muted">{CLOUD_PROVIDER_NAMES[status.provider]}</span>
          <span className="phone:hidden"> · </span>
          <strong>{account}</strong>
        </span>
        <SettingsButton size="sm" onClick={() => setConfirmSignOut(true)} disabled={!setup || signOut.isPending || turnOff.pending}>
          {mobileFolder ? "Turn off" : "Sign out"}
        </SettingsButton>
      </div>
      {setup && (isMobile(setup) || status.provider === "google_drive") && (
        <p className="m-0 text-sm text-text-soft">
          {isMobile(setup)
            ? "Nostyra also syncs slots 0–9 for SNES, Mega Drive, Master System, Game Gear and SG-1000 automatically."
            : "Google Drive sync covers saves for all desktop systems."}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-3 phone:grid phone:gap-1.5">
        <SettingsButton onClick={() => syncNow.mutate()} disabled={syncing} className="w-fit phone:w-full">
          {syncing ? "Syncing…" : "Sync now"}
        </SettingsButton>
        <p className="m-0 text-sm text-text-soft phone:text-center phone:text-xs" role="status">
          {progress && progress.total > 0
            ? `Syncing ${Math.min(progress.done + 1, progress.total)} of ${progress.total}…`
            : status.lastSyncAt !== null
              ? `Last synced ${relativeTimeInSentence(status.lastSyncAt)}${result ? ` — ${result}` : ""}`
              : result ?? "Not synced yet"}
        </p>
      </div>
      {conflicts.length > 0 && (
        <button
          type="button"
          onClick={() => queryClient.setQueryData(queryKeys.cloudBulkPrompt, conflicts)}
          className="w-fit cursor-pointer border-0 bg-transparent p-0 font-body text-sm font-bold text-link"
        >
          {conflicts.length === 1 ? "1 game needs" : `${conflicts.length} games need`} a choice — resolve
        </button>
      )}
      {status.pendingUnits > 0 && <p className="m-0 text-xs text-muted">{status.pendingUnits} saves wait to upload.</p>}
      <div className="flex flex-col gap-2">
        {TOGGLES.filter(({ field }) => !isMobile(setup) || field !== "syncStates").map(({ key, field, label, help }) => (
          <SettingsToggle
            key={key}
            label={label}
            help={help}
            checked={status[field]}
            disabled={setToggle.isPending}
            onChange={(v) => setToggle.mutate({ key, value: v })}
          />
        ))}
      </div>
      {confirmSignOut && (
        <ConfirmDialog
          title={mobileFolder ? "Stop syncing with this folder?" : `Sign out of ${CLOUD_PROVIDER_NAMES[status.provider]}?`}
          confirmLabel={mobileFolder ? "Turn off" : "Sign out"}
          onConfirm={() => isMobile(setup) ? turnOff.run(() => signOut.mutateAsync()) : signOut.mutate()}
          onClose={() => setConfirmSignOut(false)}
        >
          {mobileFolder
            ? "Saves stay on this device and in the folder."
            : "Saves stay in your cloud and on this device. Cloud saves stop syncing until you sign in again."}
        </ConfirmDialog>
      )}
    </div>
  );
}
