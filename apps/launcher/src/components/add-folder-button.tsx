import { invoke, open } from "../backend";
import { useSetupState } from "../hooks/use-library-queries";
import { useAddLibraryFolder } from "../hooks/use-library-queries";
import { SettingsButton } from "./settings/settings-button";

/** Opens the OS folder picker and adds the folder (then a rescan starts). */
export function AddFolderButton({ label = "Add ROM folder" }: { label?: string }) {
  const addFolder = useAddLibraryFolder();
  const { data: setup } = useSetupState();
  const pick = async () => {
    const path = setup?.android
      ? await invoke<string | null>("pick_android_rom_tree")
      : await open({ directory: true, multiple: false, title: "Choose a ROM folder" });
    if (typeof path === "string") addFolder.mutate(path);
  };
  return (
    <SettingsButton variant="primary" onClick={() => void pick()} disabled={addFolder.isPending} className="w-fit">
      {label}
    </SettingsButton>
  );
}
