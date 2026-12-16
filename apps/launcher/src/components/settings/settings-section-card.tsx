import type { ReactNode } from "react";

/** One titled card on the Settings page. */
export function SettingsSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex min-w-0 flex-col gap-3 rounded-card border border-border bg-surface p-6 phone:gap-f13 phone:p-f21">
      <h2 className="m-0 font-display text-lg font-semibold phone:text-base">{title}</h2>
      {children}
    </section>
  );
}
