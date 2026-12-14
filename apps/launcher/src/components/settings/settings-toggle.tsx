// Shared Settings checkbox: label (+ optional one-line help) beside a native checkbox.
import type { ReactNode } from "react";

interface SettingsToggleProps {
  label: ReactNode;
  help?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  onChange: (value: boolean) => void;
}

/** With help the box aligns to the first line (items-start + mt-0.5); a one-line
 *  toggle centres it instead so it does not sit low. */
export function SettingsToggle({ label, help, checked, disabled, onChange }: SettingsToggleProps) {
  return (
    <label className={`flex cursor-pointer ${help ? "items-start" : "items-center"} gap-3 text-sm text-text-soft phone:min-h-11 phone:py-1.5`}>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
        className={`${help ? "mt-0.5 " : ""}h-4 w-4 shrink-0 accent-[var(--color-accent)] disabled:cursor-default disabled:opacity-50`}
      />
      <span className="flex flex-col">
        {label}
        {help && <span className="text-xs text-muted">{help}</span>}
      </span>
    </label>
  );
}
