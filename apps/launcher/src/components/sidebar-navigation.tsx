import type { ReactNode } from "react";
import type { LibrarySystem } from "../api/tauri-commands-systems";
import type { RootPage } from "../navigation/route-types";
import { HomeIcon, LibraryIcon, NostyraLogoMark, SettingsIcon } from "./sidebar-icons";

interface SidebarNavigationProps {
  /** Highlighted root page; `null` on Detail. */
  currentPage: RootPage | null;
  onNavigate: (page: RootPage) => void;
  /** Games in the library (all systems). */
  gameCount?: number;
  /** Systems with games; each opens the Library filtered to it. */
  systems: LibrarySystem[];
  /** Library system filter (platform id, empty = all). */
  activeSystem: string;
  onOpenSystem: (systemId: string) => void;
}

/** Left sidebar per mockup: brand, main pages, systems list, settings pinned to the bottom. */
export function SidebarNavigation({
  currentPage,
  onNavigate,
  gameCount,
  systems,
  activeSystem,
  onOpenSystem,
}: SidebarNavigationProps) {
  return (
    <nav
      aria-label="Main"
      className="flex shrink-0 flex-row gap-1 border-t border-sidebar-border bg-sidebar px-2 py-1 md:w-[248px] md:flex-col md:gap-1.5 md:overflow-y-auto md:border-t-0 md:border-r md:px-[18px] md:py-7 md:phone:w-48 md:phone:px-2 md:phone:py-3"
    >
      <div className="hidden flex-col gap-1 px-3.5 pb-7 md:flex">
        <div className="flex items-center gap-2.5">
          <NostyraLogoMark />
          <span className="font-display text-xl font-bold tracking-[0.14em]">NOSTYRA</span>
        </div>
        <span className="pl-[38px] text-xs text-muted-dim">Old Worlds. New Ways.</span>
      </div>

      <NavButton active={currentPage === "home"} onClick={() => onNavigate("home")}>
        <HomeIcon />
        Home
      </NavButton>
      <NavButton active={currentPage === "library"} onClick={() => onNavigate("library")}>
        <LibraryIcon />
        Library
        {gameCount !== undefined && <span className="ml-auto hidden text-[13px] text-muted-dim md:block">{gameCount}</span>}
      </NavButton>

      {systems.length > 0 && (
        <h2 className="mx-3.5 mt-[22px] mb-2 hidden text-xs font-bold tracking-[0.1em] text-muted-dim md:block">SYSTEMS</h2>
      )}
      {systems.map((system) => (
        <NavButton
          className="hidden md:flex"
          key={system.id}
          active={currentPage === "library" && activeSystem === system.id}
          isCurrentPage={false}
          onClick={() => onOpenSystem(system.id)}
        >
          <SystemBadge className="text-accent">{system.shortLabel}</SystemBadge>
          {system.displayName}
          <span className="ml-auto hidden text-[13px] text-muted-dim md:block">{system.count}</span>
        </NavButton>
      ))}

      <div className="flex flex-1 md:mt-auto md:flex-none md:flex-col md:gap-1.5 md:pt-6">
        <NavButton active={currentPage === "settings"} onClick={() => onNavigate("settings")}>
          <SettingsIcon />
          Settings
        </NavButton>
      </div>
    </nav>
  );
}

interface NavButtonProps {
  active: boolean;
  className?: string;
  /** Set false for secondary entries that only mirror the current page, so aria-current stays unique. */
  isCurrentPage?: boolean;
  disabled?: boolean;
  onClick?: () => void;
  children: ReactNode;
}

/** Real <button>s keep every entry focusable for keyboard and future gamepad navigation. */
function NavButton({ active, className = "", isCurrentPage = active, disabled = false, onClick, children }: NavButtonProps) {
  const stateClasses = disabled
    ? "cursor-default text-disabled"
    : active
      ? "bg-nav-active text-white phone:bg-nav-active"
      : "cursor-pointer text-text-nav hover:bg-nav-hover hover:text-white";
  return (
    <button
      type="button"
      disabled={disabled}
      aria-current={isCurrentPage ? "page" : undefined}
      onClick={onClick}
      className={`flex min-h-11 flex-1 items-center justify-center gap-2 rounded-control border-0 bg-transparent px-2 py-2 text-left font-body text-xs font-medium md:w-full md:flex-none md:justify-start md:gap-3.5 md:px-3.5 md:py-3 md:text-[15px] ${stateClasses} ${className}`}
    >
      {children}
    </button>
  );
}

function SystemBadge({ className = "", children }: { className?: string; children: ReactNode }) {
  return <span className={`w-9 shrink-0 text-center text-[11px] font-bold ${className}`}>{children}</span>;
}
