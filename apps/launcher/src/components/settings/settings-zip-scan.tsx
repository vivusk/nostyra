import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { queryKeys } from "../../api/query-keys";
import { commands, errorMessage } from "../../api/tauri-commands";
import { useErrorToast } from "../error-toast";
import { SettingsHelp } from "./settings-help";
import { SettingsToggle } from "./settings-toggle";

/** Settings → ROM folders: opt into scanning one-ROM ZIP archives. */
export function SettingsZipScan() {
  const queryClient = useQueryClient();
  const { showError } = useErrorToast();
  const setting = useQuery({ queryKey: queryKeys.scanZipArchives, queryFn: commands.getScanZipArchives });
  const update = useMutation({
    mutationFn: commands.setScanZipArchives,
    onSuccess: (_, enabled) => {
      queryClient.setQueryData(queryKeys.scanZipArchives, enabled);
      void queryClient.invalidateQueries({ queryKey: queryKeys.scanProgress });
    },
    onError: (error) => showError("Cannot change ZIP scanning", errorMessage(error)),
  });

  return (
    <div className="flex flex-col gap-2">
      <SettingsToggle
        label="Scan ZIP archives"
        checked={setting.data ?? false}
        disabled={setting.isPending || setting.isError || update.isPending}
        onChange={(v) => update.mutate(v)}
      />
      <SettingsHelp
        more={
          <>
            Supported: NES, SNES, Mega Drive / Genesis, Master System, Game Gear, SG-1000 or GBA. Games are
            extracted temporarily when played. Turning it off keeps previously scanned ZIP games playable.
          </>
        }
      >
        One ROM per ZIP. Changing this rescans the library.
      </SettingsHelp>
      {setting.isError && <p role="alert" className="m-0 text-xs text-muted">Cannot read ZIP scan settings: {errorMessage(setting.error)}</p>}
    </div>
  );
}
