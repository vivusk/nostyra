import { open } from "../backend";
import { useAddLibraryFolder } from "../hooks/use-library-queries";
import { SettingsButton } from "./settings/settings-button";

/** Opens the OS folder picker and adds the folder (then a rescan starts). */
export function AddFolderButton({ label = "Add ROM folder" }: { label?: string }) {
  const addFolder = useAddLibraryFolder();
  const pick = async () => {
    const path = await open({ directory: true, multiple: false, title: "Choose a ROM folder" });
    if (typeof path === "string") addFolder.mutate(path);
  };
  return (
    <SettingsButton variant="primary" onClick={() => void pick()} disabled={addFolder.isPending} className="w-fit">
      {label}
    </SettingsButton>
  );
}
