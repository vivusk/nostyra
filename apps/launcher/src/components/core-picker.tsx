import { useCoreChoice, useSetCoreChoice } from "../hooks/use-core-choices";
import { coreSelectChoices, experimentalCoreText, offersCores, selectedCoreId } from "../lib/core-choice-text";
import { OWN_CORES_ENTRY } from "../lib/whats-new";
import { useNavigation } from "../navigation/navigation-context";
import { SelectControl } from "./gameplay/gameplay-setting-controls";
import { InfoIcon } from "./sidebar-icons";

interface CorePickerProps {
  systemId: string;
  /** Unique on the page. */
  controlId: string;
  /** Another page opens: a dialog around the picker closes. */
  onLeave?: () => void;
}

/** Where a game is played: which core plays its system, with a notice for one that is still
 *  being tested and a way to read about our cores. The same choice as in Settings, for all
 *  games of the system. Nothing where this device has one core only. */
export function CorePicker({ systemId, controlId, onLeave }: CorePickerProps) {
  const { navigate } = useNavigation();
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
      {notice && (
        <div className="flex items-center gap-1">
          <p className="m-0 text-xs leading-relaxed text-muted">{notice}</p>
          <button
            type="button"
            aria-label="About Nostyra's own cores"
            title="About Nostyra's own cores"
            onClick={() => {
              onLeave?.();
              navigate({ page: "whats-new", entryId: OWN_CORES_ENTRY });
            }}
            className="-my-2 flex size-9 shrink-0 cursor-pointer items-center justify-center rounded-full border-0 bg-transparent p-0 text-link hover:text-white phone:size-11"
          >
            <InfoIcon />
          </button>
        </div>
      )}
    </div>
  );
}
