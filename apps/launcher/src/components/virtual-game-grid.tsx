import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import type { Game } from "../api/tauri-commands";
import { useNavigation } from "../navigation/navigation-context";
import { systemLabel, useSystems } from "../hooks/use-system-queries";
import { GameCoverCard } from "./game-cover-card";
import type { GameCardMenuRequest } from "./game-card-menu";

/** Text height includes two title lines, metadata and their gaps below the cover. */
const DESKTOP_GRID = { minCard: 170, columnGap: 22, rowGap: 28, textHeight: 72 };
const PHONE_GRID = { minCard: 92, columnGap: 13, rowGap: 21, textHeight: 56 };
/** Android tablets: desktop card text, smaller covers (4 columns portrait, ~7 landscape). */
const TABLET_GRID = { minCard: 125, columnGap: 16, rowGap: 24, textHeight: 72 };
const GRIDS = { phone: PHONE_GRID, tablet: TABLET_GRID, desktop: DESKTOP_GRID };
type GridSize = keyof typeof GRIDS;

interface VirtualGameGridProps {
  games: Game[];
  /** Badge each card with its system (library holds games of several systems). */
  showSystem: boolean;
  sessionBusy: boolean;
  onOpen: (game: Game) => void;
  onPlay: (game: Game) => void;
  onOpenMenu?: (request: GameCardMenuRequest) => void;
  menuGameId: number | undefined;
  /** Everything above the grid inside the scroll area (its height feeds scrollMargin). */
  headerRef: RefObject<HTMLElement | null>;
}

/** Row-virtualised card grid: only visible rows (+ overscan) are mounted, so 1 000+
 *  games scroll at 60 fps. The scroll element is the shell's `<main>`; the header
 *  above the grid can change height (toolbar wrap, banners), so its size is observed
 *  and fed to `scrollMargin`. */
export function VirtualGameGrid({
  games, showSystem, sessionBusy, onOpen, onPlay, onOpenMenu, menuGameId, headerRef,
}: VirtualGameGridProps) {
  const { data: systems } = useSystems();
  const { scrollRef, library, updateLibrary } = useNavigation();
  const gridRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [gridSize, setGridSize] = useState<GridSize>("desktop");
  const [scrollMargin, setScrollMargin] = useState(0);

  useLayoutEffect(() => {
    const grid = gridRef.current;
    const scroller = scrollRef.current;
    if (!grid || !scroller) return;
    const measure = () => {
      setWidth(grid.clientWidth);
      const size = getComputedStyle(grid).getPropertyValue("--grid-size").trim();
      setGridSize(size === "phone" || size === "tablet" ? size : "desktop");
      const offset = grid.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop;
      setScrollMargin(Math.round(offset));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(grid);
    if (headerRef.current) observer.observe(headerRef.current);
    window.addEventListener("resize", measure);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [scrollRef, headerRef]);

  // Restore the scroll offset once the grid has real geometry (the rows exist), and
  // save it when the grid unmounts. Lives here, not in the page, so an evicted or
  // still-loading games list can neither lose the offset nor overwrite it with 0.
  const restored = useRef(false);
  useLayoutEffect(() => {
    const scroller = scrollRef.current;
    if (restored.current || width === 0 || !scroller) return;
    restored.current = true;
    scroller.scrollTop = library.scrollOffset;
  }, [width, scrollRef, library.scrollOffset]);
  useLayoutEffect(() => {
    const scroller = scrollRef.current;
    if (!scroller) return;
    return () => updateLibrary({ scrollOffset: scroller.scrollTop });
    // Unmount only: saved once on leave.
  }, []);

  const { minCard, columnGap, rowGap, textHeight } = GRIDS[gridSize];
  const columns = Math.max(1, Math.floor((width + columnGap) / (minCard + columnGap)));
  const cardWidth = width > 0 ? (width - columnGap * (columns - 1)) / columns : minCard;
  const rowHeight = Math.round((cardWidth * 4) / 3 + textHeight + rowGap);
  const rowCount = Math.ceil(games.length / columns);

  const virtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    // ~8 cards each side regardless of column count (keeps mounted cards near 60).
    overscan: Math.ceil(8 / columns),
    scrollMargin,
  });
  useLayoutEffect(() => virtualizer.measure(), [virtualizer, rowHeight, scrollMargin]);

  return (
    <div ref={gridRef} className="relative w-full phone:[--grid-size:phone] tablet:[--grid-size:tablet]" style={{ height: virtualizer.getTotalSize() }}>
      {virtualizer.getVirtualItems().map((row) => (
        <div
          key={row.key}
          className="absolute inset-x-0 top-0 grid"
          style={{
            transform: `translateY(${row.start - scrollMargin}px)`,
            gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
            columnGap,
          }}
        >
          {games.slice(row.index * columns, row.index * columns + columns).map((game) => (
            <GameCoverCard
              key={game.id}
              game={game}
              systemLabel={showSystem ? systemLabel(systems, game.platformId) : undefined}
              sessionBusy={sessionBusy}
              onOpen={onOpen}
              onPlay={onPlay}
              onOpenMenu={onOpenMenu}
              menuOpen={menuGameId === game.id}
            />
          ))}
        </div>
      ))}
    </div>
  );
}
