import { useBiosStatus } from "../../hooks/use-bios-queries";
import { SettingsBiosCoreRow } from "./settings-bios-core-row";

/** Settings → BIOS: one collapsed row per core that can use BIOS files, with a
 *  "Real BIOS" / "HLE" / "⚠ …" summary. Nostyra never ships or downloads BIOS files. */
export function SettingsBiosSection() {
  const { data: cores = [] } = useBiosStatus();
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-col">
        {cores.map((core) => (
          <SettingsBiosCoreRow key={core.coreId} core={core} />
        ))}
      </div>
      <p className="m-0 text-xs text-muted">
        Nostyra does not include or download BIOS files. Use a BIOS dumped from your own console.
      </p>
    </div>
  );
}
