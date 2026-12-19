import type { Game } from "../../api/tauri-commands";
import { assetUrl } from "../../lib/asset-url";
import { CoverImage } from "../cover-image";

interface RecentlyAddedRowProps {
  games: Game[];
  onOpen: (game: Game) => void;
}

/** "1994 · Platformer", falling back to the region when metadata is missing. */
function addedMeta(game: Game): string {
  const parts = [game.releaseYear, game.genre].filter(Boolean);
  return parts.length > 0 ? parts.join(" · ") : (game.region ?? "");
}

/** Up to 6 newest games: 3:4 cover tile (letterboxed art) + title + year/genre. */
export function RecentlyAddedRow({ games, onOpen }: RecentlyAddedRowProps) {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-5 phone:grid-cols-[repeat(auto-fill,minmax(92px,1fr))] phone:gap-x-f13 phone:gap-y-f21">
      {games.map((game) => (
        <button
          key={game.id}
          type="button"
          onClick={() => onOpen(game)}
          className="flex cursor-pointer flex-col gap-2.5 border-0 bg-transparent p-0 text-left font-body text-text transition-transform hover:-translate-y-[3px] phone:min-w-0 phone:gap-f5"
        >
          <CoverImage
            src={assetUrl(game.coverPath, game.coverCheckedAt)}
            title={game.title}
            className="aspect-[3/4] w-full rounded-card border border-white/6"
          />
          <span className="truncate text-sm font-semibold phone:line-clamp-2 phone:min-h-8 phone:text-xs phone:leading-4 phone:whitespace-normal">{game.title}</span>
          <span className="-mt-1.5 truncate text-xs text-muted phone:mt-0 phone:text-[11px]">{addedMeta(game)}</span>
        </button>
      ))}
    </div>
  );
}
