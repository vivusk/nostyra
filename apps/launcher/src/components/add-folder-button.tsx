import { isMobile } from "../lib/platform-flags";
import { pickMobileRomTree } from "../api/tauri-commands-folders";
import { open } from "../backend";
import { errorMessage } from "../api/tauri-commands";
import { useSetupState } from "../hooks/use-library-queries";
import { useAddLibraryFolder } from "../hooks/use-library-queries";
import { useErrorToast } from "./error-toast";
import { SettingsButton } from "./settings/settings-button";

/** Opens the OS folder picker and adds the folder (then a rescan starts). */
export function AddFolderButton({ label = "Add ROM folder" }: { label?: string }) {
  const addFolder = useAddLibraryFolder();
  const { data: setup } = useSetupState();
  const { showError } = useErrorToast();
  const pick = async () => {
    try {
      const path = isMobile(setup)
        ? await pickMobileRomTree()
        : await open({ directory: true, multiple: false, title: "Choose a ROM folder" });
      if (typeof path === "string") addFolder.mutate(path);
    } catch (error) {
      showError("Cannot open ROM folder picker", errorMessage(error));
    }
  };
  return (
    <SettingsButton variant="primary" onClick={() => void pick()} disabled={addFolder.isPending} className="w-fit">
      {label}
    </SettingsButton>
  );
}
