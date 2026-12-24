import type { GameDetail } from "../../api/tauri-commands-artwork";
import { useCoreChoices, useOtherCoreStates } from "../../hooks/use-core-choices";
import { systemLabel, useSystems } from "../../hooks/use-system-queries";
import { otherCoreStatesText } from "../../lib/core-choice-text";
import { useNavigation } from "../../navigation/navigation-context";

/** Save states of this game made with another core: kept on disk, not in the list above.
 *  Nothing when there are none (always so on the web). */
export function OtherCoreStatesNote({ game }: { game: GameDetail }) {
  const { data: others } = useOtherCoreStates(game.id);
  const { data: choices, isPending: choicesPending } = useCoreChoices();
  const { data: systems } = useSystems();
  const { navigate } = useNavigation();
  if (!others?.length || choicesPending) return null;
  const label = systemLabel(systems, game.platformId);
  const choice = choices && (choices.find(({ systemId }) => systemId === game.platformId) ?? null);
  return (
    <div className="flex max-w-[720px] flex-col gap-2 rounded-card border border-border bg-surface p-4 text-sm text-text-soft">
      {others.map((states) => (
        <p key={states.coreName} className="m-0 leading-relaxed">
          {otherCoreStatesText(states, label, choice)}
        </p>
      ))}
      {choice !== null && (
        <button
          type="button"
          onClick={() => navigate({ page: "settings", category: "emulation" })}
          className="cursor-pointer self-start border-0 bg-transparent p-0 font-body text-sm font-bold text-link"
        >
          Open Settings
        </button>
      )}
    </div>
  );
}
