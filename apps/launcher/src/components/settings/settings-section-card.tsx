import type { ReactNode } from "react";

/** One titled card on the Settings page. */
export function SettingsSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-3 rounded-card border border-border bg-surface p-6">
      <h2 className="m-0 font-display text-lg font-semibold">{title}</h2>
      {children}
    </section>
  );
}
