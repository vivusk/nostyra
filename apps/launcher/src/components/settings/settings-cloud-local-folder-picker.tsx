import { isMobile } from "../../lib/platform-flags";
import { useMutation } from "@tanstack/react-query";
import { edition, open } from "../../backend";
import { errorMessage } from "../../api/tauri-commands";
import { cloudCommands } from "../../api/tauri-commands-cloud";
import { useAccountSwitch } from "../../hooks/use-account-switch";
import { useSetCloudLocalFolder } from "../../hooks/use-cloud-queries";
import { useSetupState } from "../../hooks/use-library-queries";
import { ConfirmDialog } from "../confirm-dialog";
import { SettingsButton } from "./settings-button";

export function LocalFolderPicker({ current, label = "Choose folder…" }: { current: string; label?: string }) {
  const { data: setup } = useSetupState();
  const mobile = isMobile(setup);
  const setFolder = useSetCloudLocalFolder(!!mobile);
  const accountSwitch = useAccountSwitch(setFolder.reset);
  const picker = useMutation({
    mutationFn: () => mobile || edition === "web"
      ? cloudCommands.pickMobileSyncTree()
      : open({ directory: true, multiple: false, title: "Choose the cloud saves folder", defaultPath: current || undefined }),
    onMutate: () => setFolder.reset(),
    onSuccess: (path) => {
      if (!mobile && typeof path === "string") setFolder.mutate(path);
    },
  });
  const error = picker.error ?? (mobile && !accountSwitch.dialog ? setFolder.error : null);
  return (
    <div className="flex flex-col gap-2">
      {setup && !mobile && current && <p className="m-0 break-all text-sm text-text-soft">Folder: {current}</p>}
      <SettingsButton
        variant="primary"
        onClick={() => mobile ? accountSwitch.run(async () => {
          const uri = await picker.mutateAsync();
          if (typeof uri === "string") await setFolder.mutateAsync(uri);
        }) : picker.mutate()}
        disabled={!setup || picker.isPending || setFolder.isPending || accountSwitch.pending}
        className="w-fit phone:w-full"
      >
        {setFolder.isPending ? "Checking the folder…" : label}
      </SettingsButton>
      <p className="m-0 text-xs text-muted">
        {setup?.ios
          ? "Choose a shared folder in Files. Keep its contents available offline on each device."
          : mobile
          ? "Choose the folder your sync app (for example Syncthing) shares with your PC. It should contain nostyra-cloud. Only Nostyra’s save sync format is stored there. Let the app finish syncing before switching devices."
          : "Choose a folder shared across devices by your sync app. Keep its files available offline."}
      </p>
      {error && <p role="alert" className="m-0 text-sm text-warning">{errorMessage(error)}</p>}
      {accountSwitch.dialog && (
        <ConfirmDialog title="Use this folder for this device's saves?" confirmLabel="Switch" {...accountSwitch.dialog}>
          {errorMessage(setFolder.error)} Saves on this device may be copied to that folder.
          Existing saves in the other account or folder stay there.
        </ConfirmDialog>
      )}
    </div>
  );
}
