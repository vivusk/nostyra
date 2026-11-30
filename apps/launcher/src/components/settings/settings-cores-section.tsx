import { useSetupState } from "../../hooks/use-library-queries";
import { systemLabel, useSystems } from "../../hooks/use-system-queries";
import { SettingsCoreRow } from "./settings-core-row";

/** Settings → Cores: every emulator core, the systems it plays, status and
 *  install / re-download (collapsed rows). A missing core is also offered on the first Play of its system. */
export function SettingsCoresSection() {
  const { data: setup } = useSetupState();
  const { data: systems } = useSystems();
  return (
    <div className="flex flex-col">
      {setup?.cores.map((core) => (
        <SettingsCoreRow
          key={core.id}
          core={core}
          systemNames={core.systems.map((id) => systemLabel(systems, id)).join(", ")}
        />
      ))}
    </div>
  );
}
