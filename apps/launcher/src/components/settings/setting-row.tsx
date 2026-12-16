// Labelled settings row shared by Settings sections and the per-game Settings tab.
import type { ReactNode } from "react";

interface SettingRowProps {
  /** id of the control the label names (select / checkbox / button group). */
  controlId: string;
  label: string;
  help?: string;
  /** Game scope: this game sets its own value. */
  overridden?: boolean;
  className?: string;
  children: ReactNode;
}

/** Label (+ "Overridden" badge, one-line help) on the left, control on the right. */
export function SettingRow({ controlId, label, help, overridden, className = "", children }: SettingRowProps) {
  return (
    <div className={`flex flex-wrap items-center gap-x-6 gap-y-2 border-t border-border py-3.5 first:border-t-0 first:pt-0 phone:gap-x-f13 phone:py-f13 ${className}`}>
      <div className="flex min-w-48 flex-1 flex-col gap-0.5 phone:min-w-28">
        <span className="flex items-center gap-2">
          <label id={`${controlId}-label`} htmlFor={controlId} className="text-sm font-semibold text-text">
            {label}
          </label>
          {overridden && <span className="rounded-md bg-[#2A2A35] px-2 py-0.5 text-[11px] font-bold text-[#DAD5FF]">Overridden</span>}
        </span>
        {help && <span className="text-xs text-muted">{help}</span>}
      </div>
      {children}
    </div>
  );
}
