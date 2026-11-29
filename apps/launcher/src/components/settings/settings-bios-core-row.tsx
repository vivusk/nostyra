// Settings → BIOS: one collapsed row per core; rows with a warning open by default.
import { capabilities } from "../../backend";
import { biosCommands, type CoreBios } from "../../api/tauri-commands-bios";
import { useAddBiosFile } from "../../hooks/use-bios-queries";
import { biosStatusSummary } from "../../lib/settings-status-summary";
import { SettingsButton } from "./settings-button";
import { SettingsCollapsibleRow } from "./settings-collapsible-row";

/** What each region boots (a real BIOS from the folder, or the built-in HLE BIOS when
 *  the core has one), the files found with their version labels, and "Add BIOS file…" / "Open folder". */
export function SettingsBiosCoreRow({ core }: { core: CoreBios }) {
  const addBios = useAddBiosFile();
  const usable = core.files.filter((f) => f.valid);
  const labelled = usable.filter((f) => f.label);
  const systems = core.systemNames.join(", ");
  const status = biosStatusSummary(core);
  return (
    <SettingsCollapsibleRow title={systems} subtitle={core.coreName} status={status} defaultOpen={status.warning}>
      <div className="flex flex-col gap-3">
        <ul className="m-0 flex list-none flex-col gap-1 p-0 text-sm text-text-soft">
          {core.regions.map((r) => (
            <li key={r.region}>
              <b className="text-text">{r.label}</b>: {regionText(core, r.fileName)}
            </li>
          ))}
        </ul>
        {labelled.length > 0 && (
          <ul className="m-0 flex list-none flex-col gap-1 p-0 text-xs text-text-soft">
            {labelled.map((f) => (
              <li key={f.fileName} className="flex flex-wrap gap-x-2">
                <span className="break-all text-text">{f.fileName}</span>
                <span>{f.label}</span>
                <span className="text-muted">{f.region}</span>
                {f.warning && (
                  <span className="text-warning" role="img" aria-label="Warning">
                    ⚠ {f.warning}
                  </span>
                )}
              </li>
            ))}
          </ul>
        )}
        {core.files.some((f) => !f.valid) && (
          <p className="m-0 text-xs text-warning">
            Ignored (not a valid or known BIOS): {core.files.filter((f) => !f.valid).map((f) => f.fileName).join(", ")}
          </p>
        )}
        {usable.length === 0 && (
          <p className="m-0 text-xs text-muted">
            {core.hleFallback
              ? "No BIOS file yet. Games start with the built-in HLE BIOS."
              : `No BIOS: ${systems} cannot start without your own console's BIOS dump.`}
          </p>
        )}
        <p className="m-0 text-xs break-all text-muted">Folder: {core.folder}</p>
        <div className="flex flex-wrap gap-3">
          <SettingsButton variant="primary" onClick={() => addBios.mutate(core)} disabled={addBios.isPending}>
            Add BIOS file…
          </SettingsButton>
          {capabilities.revealInFolder && (
            <SettingsButton onClick={() => void biosCommands.openSystemFolder()}>Open folder</SettingsButton>
          )}
        </div>
      </div>
    </SettingsCollapsibleRow>
  );
}

/** What a region row says: the booted file (with model or version), the HLE
 *  fallback, or — for a core without one — that no BIOS file is there. */
function regionText(core: CoreBios, fileName: string | null) {
  if (fileName) return `Real BIOS: ${fileName}${detailOf(core, fileName)}`;
  return core.hleFallback ? "Built-in HLE BIOS — some games need a real BIOS" : "No BIOS file";
}

/** " (SCPH-1001, US)" for a file the backend identified, " (v1.60 · USA · …)" for a
 *  decoded PS2 dump, else "". */
function detailOf(core: CoreBios, fileName: string) {
  const file = core.files.find((f) => f.fileName === fileName);
  if (file?.label) return ` (${file.label})`;
  if (!file?.model) return "";
  return ` (${file.model}, ${file.region})`;
}
