import { useState } from "react";
import { edition } from "../../backend";
import { useSetupState } from "../../hooks/use-library-queries";
import { appEdition, changesFor, shortList } from "../../lib/whats-new";
import { RELEASE_NEWS } from "../../lib/whats-new-entries";
import { closeNotice, isNoticeClosed } from "../../lib/whats-new-notice";
import { useNavigation } from "../../navigation/navigation-context";
import { WhatsNewIcon } from "../sidebar-icons";

/** Top of Home: this version and its first changes in a line; opens What's New. Stays until
 *  Close, then hides for good (a later version shows again). */
export function WhatsNewNotice() {
  const { navigate } = useNavigation();
  const { data: setup } = useSetupState();
  const { version } = RELEASE_NEWS;
  const [closed, setClosed] = useState(() => isNoticeClosed(version));
  if (closed) return null;
  return (
    <section aria-label="New version" className="flex items-center rounded-card border border-accent/60 bg-surface">
      <button
        type="button"
        onClick={() => navigate({ page: "whats-new" })}
        className="flex min-w-0 flex-1 cursor-pointer items-center gap-3.5 rounded-card border-0 bg-transparent py-3 pl-[18px] text-left font-body text-sm text-text-soft hover:text-white phone:gap-f8 phone:pl-f13 [&>svg]:shrink-0 [&>svg]:text-link"
      >
        <WhatsNewIcon />
        <span className="flex min-w-0 flex-col gap-0.5">
          <span className="font-bold text-white">What's new in Nostyra {version}</span>
          <span className="line-clamp-2 phone:text-xs">{shortList(changesFor(RELEASE_NEWS, appEdition(edition, setup)))}</span>
        </span>
      </button>
      <button
        type="button"
        onClick={() => {
          closeNotice(version);
          setClosed(true);
        }}
        className="h-11 shrink-0 cursor-pointer border-0 bg-transparent px-[18px] font-body text-sm font-bold text-link hover:text-white phone:px-f13"
      >
        Close
      </button>
    </section>
  );
}
