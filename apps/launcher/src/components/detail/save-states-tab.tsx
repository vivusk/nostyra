import { isMobile } from "../../lib/platform-flags";
import { useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { queryKeys } from "../../api/query-keys";
import type { GameDetail } from "../../api/tauri-commands-artwork";
import { gameplayCommands, type SaveStateSlot } from "../../api/tauri-commands-gameplay";
import { saveSlotLabel } from "../../lib/save-slot-label";
import { useSetupState } from "../../hooks/use-library-queries";
import { useGameSession, useLaunchGame } from "../../hooks/use-game-session";
import { useDeleteSaveState, useSaveStates } from "../../hooks/use-save-state-queries";
import { useSyncBeforePlay } from "../../hooks/use-cloud-pre-play";
import { CloudSyncChip } from "./cloud-sync-chip";
import { ConfirmDialog } from "../confirm-dialog";
import { useErrorToast } from "../error-toast";
import { capabilities } from "../../backend";
import { MemoryCardsPanel } from "./memory-cards-panel";
import { OtherCoreStatesNote } from "./other-core-states-note";
import { SaveStateCard } from "./save-state-card";

/** Detail → Save states: the resume point card first (written on quit; Continue plays
 *  from it), then the used slots (the runner writes them; the list refreshes when a
 *  session ends). Load = play from that slot, after the cloud pre-play pull (desktop,
 *  signed in) and a refreshed list; Delete asks first. The cloud chip sits by the title;
 *  a note below the list counts the states another core has kept. */
export function SaveStatesTab({ game }: { game: GameDetail }) {
  const { data: states, isError } = useSaveStates(game.id);
  const { data: session } = useGameSession();
  const { mutate: launch } = useLaunchGame();
  const deleteState = useDeleteSaveState();
  // The state as it was listed when Delete was pressed: the list may change under the dialog.
  const [confirming, setConfirming] = useState<SaveStateSlot | null>(null);
  const queryClient = useQueryClient();
  const syncBeforePlay = useSyncBeforePlay();
  const { showNotice } = useErrorToast();
  // One load at a time: the cloud step may take a few seconds.
  const loading = useRef(false);

  const loadSlot = async ({ slot, coreId }: SaveStateSlot) => {
    if (loading.current) return;
    loading.current = true;
    try {
      if (!(await syncBeforePlay(game.id))) return;
      // The pull may have replaced or removed the slot: launch from the fresh list.
      const fresh = await queryClient.fetchQuery({
        queryKey: queryKeys.saveStates(game.id),
        queryFn: () => gameplayCommands.listSaveStates(game.id),
        staleTime: 0,
      });
      if (fresh.some((state) => state.slot === slot && state.coreId === coreId)) {
        launch({ gameId: game.id, loadState: slot });
      } else if (fresh.some((state) => state.coreId !== coreId)) {
        showNotice("The core of this system has changed: the list now shows its save states");
      } else showNotice(`${saveSlotLabel(slot)} is no longer in the list: the cloud sync removed it, or the core of this system has changed`);
    } catch (error) {
      console.warn("save states not refreshed; loading the slot", error);
      launch({ gameId: game.id, loadState: slot });
    } finally {
      loading.current = false;
    }
  };

  const running = session?.gameId === game.id;
  // Same rules as the hero Play button.
  const mobile = isMobile(useSetupState().data);
  const loadDisabledReason = mobile ? "Load this state from the in-game menu"
    : game.missing
    ? "The ROM file is missing"
    : running ? "The game is running"
    : session ? "Another game is running"
    : null;
  const deleteDisabledReason = running ? "Close the game first: it is running right now" : null;

  if (!states) return isError ? <p className="m-0 text-text-soft">The save states could not be loaded.</p> : null;

  return (
    <section aria-labelledby="save-states-title" className="flex flex-col gap-5 phone:gap-f13">
      <div className="flex flex-wrap items-center gap-3">
        <h2 id="save-states-title" className="m-0 font-display text-[22px] font-semibold phone:text-base">
          Save states
        </h2>
        {capabilities.cloudSaves && <CloudSyncChip gameId={game.id} />}
      </div>
      {states.length === 0 ? (
        <p className="m-0 max-w-[720px] rounded-[14px] border border-dashed border-[#33333D] bg-surface p-7 leading-relaxed text-text-soft phone:p-f21">
          {mobile
            ? "No shared save states yet. Systems that share states with desktop list them here; other systems keep them in the in-game menu."
            : "No save states yet. Press F1 in-game or use the pause menu (Esc)."}
        </p>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(220px,1fr))] gap-5 phone:grid-cols-[repeat(auto-fill,minmax(min(100%,200px),1fr))] phone:gap-f13">
          {states.map((state) => (
            <SaveStateCard
              key={state.slot}
              state={state}
              loadDisabledReason={loadDisabledReason}
              deleteDisabledReason={deleteDisabledReason}
              onLoad={() => void loadSlot(state)}
              onDelete={() => setConfirming(state)}
            />
          ))}
        </div>
      )}
      <OtherCoreStatesNote game={game} />
      {!mobile && capabilities.memoryCards && <MemoryCardsPanel gameId={game.id} running={running} missing={game.missing} />}
      {confirming !== null && (
        <ConfirmDialog
          title={`Delete ${saveSlotLabel(confirming.slot).toLowerCase()}?`}
          confirmLabel="Delete"
          danger
          onConfirm={() => deleteState.mutate({ gameId: game.id, slot: confirming.slot, coreId: confirming.coreId })}
          onClose={() => setConfirming(null)}
        >
          {confirming.slot === "auto"
            ? "The next Play starts the game fresh. A new resume point is written when you quit a game."
            : "The save state and its thumbnail are removed from disk. This cannot be undone."}
        </ConfirmDialog>
      )}
    </section>
  );
}
