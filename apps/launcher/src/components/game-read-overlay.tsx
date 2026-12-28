import { useQuery } from "@tanstack/react-query";
import { commands } from "../api/tauri-commands";
import type { GameReadProgressEvent } from "../api/tauri-events";
import { queryKeys } from "../api/query-keys";
import { useGameDetail } from "../hooks/use-game-detail-queries";

/** A scan lists a large game by its header only. When its file is needed before the
 *  background got to it (Play, a setting of its own), this says how far reading is. */
export function GameReadOverlay() {
  const { data: read } = useQuery<GameReadProgressEvent | null>({
    queryKey: queryKeys.gameRead,
    queryFn: () => null,
    staleTime: Infinity,
  });
  const { data: detail } = useGameDetail(read?.gameId ?? null);
  if (!read) return null;
  const percent = read.total > 0 ? Math.floor((100 * read.done) / read.total) : 0;
  return (
    <div role="status" className="fixed inset-0 z-40 flex items-center justify-center bg-app-bg/80 backdrop-blur-sm">
      <div className="flex w-[min(440px,calc(100vw-48px))] flex-col gap-4 rounded-card border border-border-strong bg-surface-raised px-7 py-6">
        <span className="font-display text-lg font-semibold">Reading {detail?.title ?? "the game"}… {percent}%</span>
        <progress aria-label="Reading the game" max={100} value={percent} className="h-1.5 w-full accent-accent" />
        <div className="flex items-center justify-between gap-4">
          <span className="text-sm text-text-soft">Only needed the first time.</span>
          <button
            type="button"
            autoFocus
            onClick={() => void commands.cancelPrepareGame(read.gameId)}
            className="cursor-pointer rounded-lg border border-border-strong bg-transparent px-4 py-2 text-sm font-semibold text-text-soft hover:text-text"
          >
            Cancel
          </button>
        </div>
      </div>
    </div>
  );
}
