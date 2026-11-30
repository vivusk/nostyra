import { useCreateBugReport, useOpenLogsFolder } from "../../hooks/use-bug-report";
import { SettingsButton } from "./settings-button";
import { SettingsHelp } from "./settings-help";

/** Settings → About → Logs: open the logs folder, or zip the recent logs for an issue. */
export function SettingsLogsRow() {
  const openFolder = useOpenLogsFolder();
  const bugReport = useCreateBugReport();

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-3">
        <h3 className="m-0 flex-1 font-body text-sm font-bold text-text">Logs</h3>
        <SettingsButton size="md" onClick={() => openFolder.mutate()} className="shrink-0">
          Open logs folder
        </SettingsButton>
        <SettingsButton size="md" onClick={() => bugReport.mutate()} disabled={bugReport.isPending} className="shrink-0">
          {bugReport.isPending ? "Creating…" : "Create bug report"}
        </SettingsButton>
      </div>
      <SettingsHelp
        more={
          <>
            Logs are cleaned up automatically. The zip holds recent logs and system details (no games, saves or
            passwords). Logs contain file paths, which may include your user name.
          </>
        }
      >
        Logs stay on this PC. A bug report zips the recent logs for a GitHub issue.
      </SettingsHelp>
    </div>
  );
}
