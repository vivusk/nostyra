// Settings → Emulator cores → "Core per system": one select per system with two cores or more.
import type { SystemCoreChoice } from "../../api/tauri-commands-core-choice";
import { capabilities } from "../../backend";
import { useCoreChoices, useSetCoreChoice } from "../../hooks/use-core-choices";
import { coreSelectChoices, selectedCoreId, unavailableCoreText } from "../../lib/core-choice-text";
import { ExperimentalBadge } from "../experimental-badge";
import { SelectControl } from "../gameplay/gameplay-setting-controls";
import { SettingRow } from "./setting-row";

/** Nothing is stored until the user picks another core; the choice counts from the next Play. */
export function SettingsCoreChoiceList() {
  const { data: choices, isError } = useCoreChoices();
  if (isError) return <p className="m-0 text-sm text-text-soft">The core choices could not be loaded.</p>;
  if (!choices?.length) return null;
  return (
    <div className="flex flex-col gap-3">
      <h3 className="m-0 font-body text-sm font-bold text-text">Core per system</h3>
      <p className="m-0 text-xs leading-relaxed text-muted">
        Games play on Nostyra cores unless you choose another one here. They are new and still being tested: if a game
        does not run, choose the other core of its system. Save states are separate for each core: states made with
        one core are kept but cannot be loaded by the other. In-game saves are shared.{capabilities.cloudSaves && " Your choice syncs to your other devices when cloud saves are on."}
      </p>
      <div className="flex flex-col">
        {choices.map((choice) => (
          <CoreChoiceRow key={choice.systemId} choice={choice} />
        ))}
      </div>
    </div>
  );
}

function CoreChoiceRow({ choice }: { choice: SystemCoreChoice }) {
  const { mutate: setCore } = useSetCoreChoice();
  const controlId = `core-choice-${choice.systemId}`;
  const selected = selectedCoreId(choice);
  const experimental = choice.options.some((option) => option.coreId === selected && option.experimental);
  return (
    <SettingRow controlId={controlId} label={choice.systemName} help={unavailableCoreText(choice)}>
      <div className="flex min-w-0 flex-wrap items-center gap-3">
        {experimental && <ExperimentalBadge />}
        <SelectControl
          controlId={controlId}
          choices={coreSelectChoices(choice)}
          value={selected}
          onChange={(coreId) => coreId !== null && setCore({ systemId: choice.systemId, coreId })}
        />
      </div>
    </SettingRow>
  );
}
