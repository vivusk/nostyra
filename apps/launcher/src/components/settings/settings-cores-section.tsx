import { capabilities } from "../../backend";
import { useSetupState } from "../../hooks/use-library-queries";
import { systemLabel, useSystems } from "../../hooks/use-system-queries";
import { isMobile } from "../../lib/platform-flags";
import { SettingsCoreChoiceList } from "./settings-core-choice-list";
import { SettingsCoreRow } from "./settings-core-row";

/** Settings → Cores: which core plays each system, then every downloadable core with the
 *  systems it plays, status and install / re-download (collapsed rows). A missing core is
 *  also offered on the first Play of its system. Cores that ship with the app are only in
 *  the choice: there is nothing to download, so the mobile apps and the web edition
 *  show the choice alone. */
export function SettingsCoresSection() {
  const { data: setup } = useSetupState();
  const { data: systems } = useSystems();
  if (isMobile(setup) || !capabilities.coreDownload) return <SettingsCoreChoiceList />;
  return (
    <div className="flex flex-col gap-6">
      <SettingsCoreChoiceList />
      <div className="flex flex-col gap-1">
        <h3 className="m-0 font-body text-sm font-bold text-text">Core downloads</h3>
        {setup?.cores
          .filter((core) => !core.bundled)
          .map((core) => (
            <SettingsCoreRow
              key={core.id}
              core={core}
              systemNames={core.systems.map((id) => systemLabel(systems, id)).join(", ")}
            />
          ))}
      </div>
    </div>
  );
}
