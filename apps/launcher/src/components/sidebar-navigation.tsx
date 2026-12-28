import type { ReactNode } from "react";
import type { LibrarySystem } from "../api/tauri-commands-systems";
import type { RootPage } from "../navigation/route-types";
import { HomeIcon, LibraryIcon, NostyraLogoMark, SettingsIcon, WhatsNewIcon } from "./sidebar-icons";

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

/** Left sidebar per mockup: brand, main pages, systems list, settings pinned to the bottom.
 *  Phones: bottom tab bar. Android tablets: 88 px rail (logo mark, icon pills, no systems). */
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
      className="flex shrink-0 flex-row gap-1 border-t border-sidebar-border bg-sidebar px-2 py-1 md:w-[248px] md:flex-col md:gap-1.5 md:overflow-y-auto md:border-t-0 md:border-r md:px-[18px] md:py-7 md:phone:w-48 md:phone:px-2 md:phone:py-3 tablet:w-[88px] tablet:flex-col tablet:items-center tablet:gap-3 tablet:border-t-0 tablet:border-r tablet:px-0 tablet:py-6"
    >
      <div className="hidden flex-col gap-1 px-3.5 pb-7 md:flex tablet:flex tablet:px-0 tablet:pb-4">
        <div className="flex items-center gap-2.5">
          <NostyraLogoMark />
          <span className="font-display text-xl font-bold tracking-[0.14em] tablet:hidden">NOSTYRA</span>
        </div>
        <span className="pl-[38px] text-xs text-muted-dim tablet:hidden">Old Worlds. New Ways.</span>
      </div>

      <NavButton active={currentPage === "home"} onClick={() => onNavigate("home")}>
        <HomeIcon />
        Home
      </NavButton>
      <NavButton active={currentPage === "whats-new"} onClick={() => onNavigate("whats-new")}>
        <WhatsNewIcon />
        What's New
      </NavButton>
      <NavButton active={currentPage === "library"} onClick={() => onNavigate("library")}>
        <LibraryIcon />
        Library
        {gameCount !== undefined && <span className="ml-auto hidden text-[13px] text-muted-dim md:block tablet:hidden">{gameCount}</span>}
      </NavButton>

      {systems.length > 0 && (
        <h2 className="mx-3.5 mt-[22px] mb-2 hidden text-xs font-bold tracking-[0.1em] text-muted-dim md:block tablet:hidden">SYSTEMS</h2>
      )}
      {systems.map((system) => (
        <NavButton
          className="hidden md:flex tablet:hidden"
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

      <div className="flex flex-1 md:mt-auto md:flex-none md:flex-col md:gap-1.5 md:pt-6 tablet:mt-auto tablet:flex-none tablet:pt-0">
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
      ? "bg-nav-active text-white phone:bg-nav-active tablet:font-bold tablet:[&>svg]:bg-accent/22 tablet:[&>svg]:text-[#c9c0ff]"
      : "cursor-pointer text-text-nav hover:bg-nav-hover hover:text-white";
  return (
    <button
      type="button"
      disabled={disabled}
      aria-current={isCurrentPage ? "page" : undefined}
      onClick={onClick}
      className={`flex min-h-11 flex-1 flex-col items-center justify-center gap-1 rounded-control border-0 bg-transparent px-1 py-1.5 text-left font-body text-xs font-medium whitespace-nowrap md:w-full md:flex-none md:flex-row md:justify-start md:whitespace-normal md:gap-3.5 md:px-3.5 md:py-3 md:text-[15px] tablet:w-[72px] tablet:flex-none tablet:flex-col tablet:justify-center tablet:gap-1 tablet:bg-transparent tablet:px-0 tablet:py-1 tablet:text-xs tablet:hover:bg-transparent tablet:[&>svg]:box-content tablet:[&>svg]:rounded-2xl tablet:[&>svg]:px-[18px] tablet:[&>svg]:py-1.5 ${stateClasses} ${className}`}
    >
      {children}
    </button>
  );
}

function SystemBadge({ className = "", children }: { className?: string; children: ReactNode }) {
  return <span className={`w-9 shrink-0 text-center text-[11px] font-bold ${className}`}>{children}</span>;
}
