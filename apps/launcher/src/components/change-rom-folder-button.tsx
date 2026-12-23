import { isMobile } from "../lib/platform-flags";
import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { commands, errorMessage, type LibraryFolder } from "../api/tauri-commands";
import { queryKeys } from "../api/query-keys";
import { pickMobileRomTree } from "../api/tauri-commands-folders";
import { open } from "../backend";
import { useSetupState, useStartScan } from "../hooks/use-library-queries";
import { useErrorToast } from "./error-toast";

/** First-run "Change…": picks another ROM folder, adds it, then drops the previous
 *  ones (re-picking the same folder keeps it) and rescans. */
export function ChangeRomFolderButton({ current }: { current: LibraryFolder[] }) {
  const queryClient = useQueryClient();
  const startScan = useStartScan();
  const { data: setup } = useSetupState();
  const { showError } = useErrorToast();
  const [busy, setBusy] = useState(false);
  const change = async () => {
    let ref: string | string[] | null;
    try {
      ref = isMobile(setup)
        ? await pickMobileRomTree()
        : await open({ directory: true, multiple: false, title: "Choose a ROM folder" });
    } catch (error) {
      showError("Cannot open ROM folder picker", errorMessage(error));
      return;
    }
    if (typeof ref !== "string") return;
    setBusy(true);
    try {
      const added = await commands.addLibraryFolder(ref);
      for (const folder of current) {
        if (folder.id !== added.id) await commands.removeLibraryFolder(folder.id);
      }
      startScan.mutate();
    } catch (err) {
      showError("Cannot change folder", errorMessage(err));
    } finally {
      setBusy(false);
      // Everything except the update status (a refetch would re-run the network check).
      await queryClient.invalidateQueries({ predicate: (q) => q.queryKey[0] !== queryKeys.updateStatus[0] });
    }
  };
  return (
    <button
      type="button"
      onClick={() => void change()}
      disabled={busy}
      className="h-9 w-fit cursor-pointer rounded-control border border-border-strong bg-transparent px-4 font-body text-sm font-bold text-text-soft hover:text-white disabled:cursor-default disabled:opacity-50"
    >
      Change…
    </button>
  );
}
