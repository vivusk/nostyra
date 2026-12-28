import { useEffect, useRef } from "react";
import { edition } from "../backend";
import { BackPill } from "../components/back-pill";
import { ChevronRightIcon } from "../components/sidebar-icons";
import { useSetupState } from "../hooks/use-library-queries";
import { appEdition, CHANGE_KINDS, changesFor, type ShownChange } from "../lib/whats-new";
import { RELEASE_NEWS } from "../lib/whats-new-entries";
import { backLabelOf, useNavigation } from "../navigation/navigation-context";
import { PageHeader } from "./page-header";

const KIND_LABEL = Object.fromEntries(CHANGE_KINDS.map(({ kind, label }) => [kind, label]));

/** The entry read last: Back returns to its place in the list. */
let lastRead: string | null = null;

/** What's New: the changes of this version since the last one; `entryId` opens one of them. */
export function WhatsNewPage({ entryId }: { entryId?: string }) {
  const { data: setup } = useSetupState();
  const changes = changesFor(RELEASE_NEWS, appEdition(edition, setup));
  const open = changes.find(({ id }) => id === entryId);
  return open ? <ChangeDetail change={open} /> : <ChangeList changes={changes} />;
}

function ChangeList({ changes }: { changes: ShownChange[] }) {
  const { navigate } = useNavigation();
  const returnTo = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    returnTo.current?.focus();
    lastRead = null;
  }, []);
  const read = (id: string) => {
    lastRead = id;
    navigate({ page: "whats-new", entryId: id });
  };
  return (
    <div className="flex max-w-3xl flex-col gap-7 phone:gap-f21">
      <PageHeader title="What's New" subtitle={`Version ${RELEASE_NEWS.version}: what changed since ${RELEASE_NEWS.since}`} />
      {CHANGE_KINDS.map(({ kind, label }) => {
        const ofKind = changes.filter((change) => change.kind === kind);
        if (ofKind.length === 0) return null;
        return (
          <section key={kind} aria-labelledby={`whats-new-${kind}`} className="flex flex-col gap-3">
            <h2 id={`whats-new-${kind}`} className="m-0 font-display text-xl font-semibold">
              {label}
            </h2>
            <ul className="m-0 flex list-none flex-col gap-2 p-0">
              {ofKind.map((change) => (
                <li key={change.id}>
                  <button
                    ref={change.id === lastRead ? returnTo : undefined}
                    type="button"
                    onClick={() => read(change.id)}
                    className="flex w-full cursor-pointer items-center gap-4 rounded-card border border-border bg-surface px-5 py-4 text-left font-body text-text hover:border-border-strong hover:bg-surface-raised phone:px-4 phone:py-3"
                  >
                    <span className="flex min-w-0 flex-1 flex-col gap-1">
                      <span className="font-bold">{change.title}</span>
                      <span className="text-sm leading-relaxed text-text-soft">{change.summary}</span>
                    </span>
                    <ChevronRightIcon />
                  </button>
                </li>
              ))}
            </ul>
          </section>
        );
      })}
    </div>
  );
}

function ChangeDetail({ change }: { change: ShownChange }) {
  const { back, previous } = useNavigation();
  return (
    <article className="flex max-w-2xl flex-col gap-6 phone:gap-f21">
      <BackPill label={backLabelOf(previous)} onClick={back} />
      <PageHeader title={change.title} subtitle={`${KIND_LABEL[change.kind]} in version ${RELEASE_NEWS.version}`} />
      <div className="flex flex-col gap-4 leading-relaxed text-text-soft">
        <p className="m-0 text-lg text-text phone:text-base">{change.summary}</p>
        {change.details.map((text) => (
          <p key={text} className="m-0">
            {text}
          </p>
        ))}
      </div>
    </article>
  );
}
