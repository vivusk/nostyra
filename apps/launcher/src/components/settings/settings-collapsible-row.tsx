// Collapsible Settings row (Cores, BIOS): title + status summary; details open in place.
import { useId, useState, type ReactNode } from "react";
import type { StatusSummary } from "../../lib/settings-status-summary";

interface Props {
  title: string;
  subtitle?: string;
  status: StatusSummary;
  /** Read on mount only. */
  defaultOpen?: boolean;
  children: ReactNode;
}

/** Header button (aria-expanded) with title, subtitle and status; the panel renders only when open. */
export function SettingsCollapsibleRow({ title, subtitle, status, defaultOpen, children }: Props) {
  const [open, setOpen] = useState(defaultOpen ?? false);
  const panelId = useId();
  return (
    <div className="border-t border-border first:border-t-0">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => setOpen((v) => !v)}
        className="flex w-full cursor-pointer flex-wrap items-center gap-x-3 gap-y-1 border-0 bg-transparent px-0 py-3 text-left font-body text-text"
      >
        <span className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-2">
          <span className="text-sm font-bold">{title}</span>
          {subtitle && <span className="min-w-0 text-sm text-muted">{subtitle}</span>}
        </span>
        <span className={`flex items-center gap-2 text-xs ${status.warning ? "text-warning" : "text-text-soft"}`}>
          {status.warning && <span aria-hidden="true">⚠</span>}
          {status.label}
          <span aria-hidden="true" className="text-muted">
            {open ? "▴" : "▾"}
          </span>
        </span>
      </button>
      {open && (
        <div id={panelId} className="pb-4">
          {children}
        </div>
      )}
    </div>
  );
}
