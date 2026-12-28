// What's New: the changes of this version since the one before, for the edition that shows
// them. Pure (node --test); the texts are in `whats-new-entries.ts`.

export type AppEdition = "desktop" | "android" | "ios" | "web";
export type ChangeKind = "new" | "improved" | "fixed";

/** A paragraph of the detail page; `only`: for the editions it is true of (default: all that
 *  show the entry). */
export type ChangeParagraph = string | { text: string; only: AppEdition[] };

export interface ReleaseChange {
  /** Stable name for the route. */
  id: string;
  kind: ChangeKind;
  title: string;
  /** One line in the list. */
  summary: string;
  details: ChangeParagraph[];
  /** Editions that have the change; omitted = all. */
  only?: AppEdition[];
}

export interface ReleaseNews {
  version: string;
  /** The release that the changes are counted from. */
  since: string;
  changes: ReleaseChange[];
}

/** The entry that the (i) beside a Nostyra core opens. */
export const OWN_CORES_ENTRY = "nostyra-cores";

/** A change as one edition shows it. */
export interface ShownChange extends Omit<ReleaseChange, "details" | "only"> {
  details: string[];
}

export const CHANGE_KINDS: { kind: ChangeKind; label: string }[] = [
  { kind: "new", label: "New" },
  { kind: "improved", label: "Improved" },
  { kind: "fixed", label: "Fixed" },
];

/** The edition that runs: Tauri reports "desktop" on phones, too. */
export function appEdition(edition: string, setup?: { android?: boolean; ios?: boolean }): AppEdition {
  if (edition === "web") return "web";
  if (setup?.android) return "android";
  return setup?.ios ? "ios" : "desktop";
}

export function changesFor(news: ReleaseNews, edition: AppEdition): ShownChange[] {
  return news.changes
    .filter(({ only }) => !only || only.includes(edition))
    .map(({ id, kind, title, summary, details }) => ({
      id,
      kind,
      title,
      summary,
      details: details.flatMap((part) => {
        if (typeof part === "string") return [part];
        return part.only.includes(edition) ? [part.text] : [];
      }),
    }));
}

/** The first changes in a line: "A · B · C · and 5 more". */
export function shortList(changes: { title: string }[], count = 3): string {
  const titles = changes.slice(0, count).map(({ title }) => title);
  const more = changes.length - titles.length;
  return (more > 0 ? [...titles, `and ${more} more`] : titles).join(" · ");
}
