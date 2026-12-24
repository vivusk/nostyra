import { isMobile } from "../../lib/platform-flags";
import { useSetupState } from "../../hooks/use-library-queries";
import { useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { GameDetail } from "../../api/tauri-commands-artwork";
import type { NetplayJoinRole } from "../../api/tauri-commands-netplay";
import { capabilities } from "../../backend";
import { plainCoreName } from "../../lib/core-choice-text";
import { playOnlineState } from "../../lib/netplay-rules";
import { NetplayHostDialog } from "./netplay-host-dialog";
import { NetplayJoinDialog } from "./netplay-join-dialog";
import { PlayOnlineDesktopOnlyDialog } from "./play-online-desktop-only-dialog";

type MenuDialog = { kind: "host" } | { kind: "join"; role: NetplayJoinRole } | { kind: "desktop-only" } | null;

const ITEM =
  "flex w-full cursor-pointer items-center rounded-control border-0 bg-transparent px-3 py-2.5 text-left font-body text-sm font-semibold text-text-soft hover:bg-nav-hover hover:text-white focus:bg-nav-hover focus:outline-none disabled:cursor-default disabled:bg-transparent disabled:text-muted";
const MENU_GAP = 6;
const VIEWPORT_GUTTER = 8;

/** Detail header "Play online ▾" (systems the registry offers): Host game, Join with
 *  code, Watch with code. Disabled with a reason when offline, the ROM is missing or a
 *  game runs; only Host is when the core that plays here is not for online play (guests
 *  play on the host's core). The menu identifies Experimental systems. Web edition: the same button opens a
 *  "desktop app only" notice instead of the menu. */
export function PlayOnlineMenu({ game, sessionRunning }: { game: GameDetail; sessionRunning: boolean }) {
  // Menu anchor in viewport coordinates; null = closed. The menu is portalled to <body>
  // with fixed positioning because the detail hero clips overflowing children.
  const [anchor, setAnchor] = useState<{ edge: "top" | "bottom"; offset: number; left: number; maxHeight: number } | null>(null);
  const open = anchor !== null;
  const [dialog, setDialog] = useState<MenuDialog>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const experimentalNote = useId();
  const { visible, disabledReason, desktopOnly, canHost, experimental } = playOnlineState(
    capabilities.netplay,
    game,
    sessionRunning,
  );
  const setOpen = (next: boolean) => {
    const rect = next ? rootRef.current?.getBoundingClientRect() : undefined;
    if (!rect) {
      setAnchor(null);
      return;
    }
    const below = window.innerHeight - rect.bottom;
    const above = rect.top;
    const openAbove = below < 140 + (experimental ? 60 : 0) + (canHost ? 0 : 60) && above > below;
    setAnchor({
      edge: openAbove ? "bottom" : "top",
      offset: (openAbove ? window.innerHeight - rect.top : rect.bottom) + MENU_GAP,
      left: rect.left,
      maxHeight: (openAbove ? above : below) - MENU_GAP - VIEWPORT_GUTTER,
    });
  };

  // Click outside / Escape / scroll / resize closes the menu (fixed position would drift).
  useEffect(() => {
    if (!open) return;
    const close = (e: Event) => {
      const target = e.target instanceof Node ? e.target : null;
      const inMenu = menuRef.current?.contains(target);
      const inside = rootRef.current?.contains(target) || inMenu;
      const shouldClose =
        e instanceof KeyboardEvent ? e.key === "Escape" : e.type === "mousedown" ? !inside : !inMenu;
      if (shouldClose) setAnchor(null);
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", close);
    window.addEventListener("resize", close);
    window.addEventListener("scroll", close, true);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", close);
      window.removeEventListener("resize", close);
      window.removeEventListener("scroll", close, true);
    };
  }, [open]);

  const mobile = isMobile(useSetupState().data);
  if (mobile || !visible) return null;
  const choose = (next: MenuDialog) => () => {
    setOpen(false);
    setDialog(next);
  };

  return (
    <div ref={rootRef} className="relative flex items-center">
      <button
        type="button"
        aria-haspopup={desktopOnly ? "dialog" : "menu"}
        aria-expanded={desktopOnly ? undefined : open}
        disabled={disabledReason !== null}
        title={disabledReason ?? undefined}
        onClick={() => (desktopOnly ? setDialog({ kind: "desktop-only" }) : setOpen(!open))}
        className="inline-flex h-14 cursor-pointer items-center gap-2 rounded-card border border-border-strong bg-[rgba(10,10,16,0.6)] px-6 font-body text-[15px] font-bold text-text hover:border-accent disabled:cursor-default disabled:opacity-60 phone:h-11 phone:px-3 phone:text-xs"
      >
        Play online
        {!desktopOnly && (
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" aria-hidden="true">
            <path d="M6 9l6 6 6-6" />
          </svg>
        )}
      </button>
      {anchor && createPortal(
        <div
          ref={menuRef}
          style={{
            [anchor.edge]: anchor.offset,
            left: `clamp(${VIEWPORT_GUTTER}px, ${anchor.left}px, calc(100% - 14rem - ${VIEWPORT_GUTTER}px))`,
            maxHeight: anchor.maxHeight,
          }}
          className="fixed z-50 w-56 max-w-[calc(100vw-16px)] overflow-y-auto rounded-control border border-border-strong bg-surface-raised p-1.5 shadow-xl"
        >
          {experimental && (
            <div id={experimentalNote} className="mb-1 border-b border-border px-3 pt-1.5 pb-2 text-xs">
              <p className="m-0 font-semibold text-warning">Experimental</p>
              <p className="m-0 text-muted">Online play may desync.</p>
            </div>
          )}
          <div role="menu" aria-label="Play online" aria-describedby={experimental ? experimentalNote : undefined} className="flex flex-col gap-0.5">
            <button
              type="button"
              role="menuitem"
              autoFocus={canHost}
              disabled={!canHost}
              onClick={choose({ kind: "host" })}
              className={ITEM}
            >
              <span className="flex flex-col">
                Host game…
                {!canHost && (
                  <span className="text-xs font-normal">
                    {plainCoreName(game.coreName) ?? "This core"} cannot host online games. Choose another core in
                    Settings → Emulator cores.
                  </span>
                )}
              </span>
            </button>
            <button
              type="button"
              role="menuitem"
              autoFocus={!canHost}
              onClick={choose({ kind: "join", role: "player" })}
              className={ITEM}
            >
              Join with code…
            </button>
            <button type="button" role="menuitem" onClick={choose({ kind: "join", role: "spectator" })} className={ITEM}>
              Watch with code…
            </button>
          </div>
        </div>,
        document.body,
      )}
      {dialog?.kind === "host" && <NetplayHostDialog game={game} onClose={() => setDialog(null)} />}
      {dialog?.kind === "join" && <NetplayJoinDialog initialRole={dialog.role} onClose={() => setDialog(null)} />}
      {dialog?.kind === "desktop-only" && <PlayOnlineDesktopOnlyDialog onClose={() => setDialog(null)} />}
    </div>
  );
}
