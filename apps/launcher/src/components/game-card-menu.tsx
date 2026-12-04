import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import type { Game } from "../api/tauri-commands";

export interface GameCardMenuRequest {
  game: Game;
  trigger: HTMLButtonElement;
  point?: { x: number; y: number };
}

interface GameCardMenuProps {
  request: GameCardMenuRequest;
  onClose: () => void;
  onDelete: (game: Game) => void;
}

/** Portalled so the menu opens above every virtual grid row. */
export function GameCardMenu({ request, onClose, onDelete }: GameCardMenuProps) {
  const menuRef = useRef<HTMLDivElement>(null);
  const { game, trigger, point } = request;
  const rect = trigger.getBoundingClientRect();
  const width = 160;
  const left = Math.max(8, Math.min(point?.x ?? rect.right - width, window.innerWidth - width - 8));
  const top = point?.y ?? rect.bottom + 6;
  const opensUp = top + 56 > window.innerHeight;

  useEffect(() => {
    const closeOutside = (event: PointerEvent) => {
      if (event.target instanceof Node && !menuRef.current?.contains(event.target) && !trigger.contains(event.target)) {
        onClose();
      }
    };
    document.addEventListener("pointerdown", closeOutside);
    window.addEventListener("resize", onClose);
    window.addEventListener("scroll", onClose, true);
    return () => {
      document.removeEventListener("pointerdown", closeOutside);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("scroll", onClose, true);
    };
  }, [onClose, trigger]);

  return createPortal(
    <div
      ref={menuRef}
      role="menu"
      aria-label={`Actions for ${game.title}`}
      style={{
        width,
        left,
        top: opensUp ? point?.y ?? rect.top - 6 : top,
        transform: opensUp ? "translateY(-100%)" : undefined,
      }}
      onKeyDown={(event) => {
        if (event.key !== "Escape" && event.key !== "Tab") return;
        if (event.key === "Escape") event.preventDefault();
        trigger.focus();
        onClose();
      }}
      className="fixed z-50 rounded-control border border-border-strong bg-surface-raised p-1.5 shadow-xl"
    >
      <button
        type="button"
        role="menuitem"
        autoFocus
        onClick={() => {
          trigger.focus();
          onDelete(game);
        }}
        className="w-full cursor-pointer rounded-control border-0 bg-transparent px-3 py-2.5 text-left font-body text-sm font-semibold text-danger hover:bg-danger/10 focus:bg-danger/10"
      >
        Delete game
      </button>
    </div>,
    document.body,
  );
}
