import { useCoreChoice, useSetCoreChoice } from "../hooks/use-core-choices";
import { coreSelectChoices, experimentalCoreText, offersCores, selectedCoreId } from "../lib/core-choice-text";
import { SelectControl } from "./gameplay/gameplay-setting-controls";

/** Where a game is played: which core plays its system, with a notice for one that is still
 *  being tested. The same choice as in Settings, for all games of the system. Nothing where
 *  this device has one core only. `controlId`: unique on the page. */
export function CorePicker({ systemId, controlId }: { systemId: string; controlId: string }) {
  const choice = useCoreChoice(systemId);
  const { mutate: setCore } = useSetCoreChoice();
  if (!choice || !offersCores(choice)) return null;
  const notice = experimentalCoreText(choice);
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1.5">
        <label htmlFor={controlId} className="text-sm text-text-soft phone:text-xs">
          Core for {choice.systemName}
        </label>
        <SelectControl
          controlId={controlId}
          choices={coreSelectChoices(choice)}
          value={selectedCoreId(choice)}
          onChange={(coreId) => coreId !== null && setCore({ systemId, coreId })}
        />
      </div>
      {notice && <p className="m-0 text-xs leading-relaxed text-muted">{notice}</p>}
    </div>
  );
}
