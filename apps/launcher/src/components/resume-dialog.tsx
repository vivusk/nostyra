import { useEffect, useRef, useState } from "react";
import type { ResumeWarning } from "../api/tauri-commands-gameplay";
import { useCoreChoicePending, useOtherCoreStates } from "../hooks/use-core-choices";
import { useGameDetail } from "../hooks/use-game-detail-queries";
import { useResumeInfo } from "../hooks/use-resume-info-query";
import { assetUrl, useResolvedAsset } from "../lib/asset-url";
import { keptStatesText } from "../lib/core-choice-text";
import { relativeTimeInSentence } from "../lib/relative-time";
import { CorePicker } from "./core-picker";

const WARNING_TEXT: Record<Exclude<ResumeWarning, "state-incompatible">, string> = {
  "sram-newer": "Your in-game save is newer than this resume point",
  "patch-changed": "The ROM patch changed",
  "core-version-changed": "Core version changed",
};

const BUTTON = "h-11 cursor-pointer rounded-control px-3 text-sm font-body font-bold whitespace-nowrap disabled:cursor-default disabled:opacity-60 sm:px-5 sm:text-base";

interface ResumeDialogProps {
  gameId: number;
  /** A Play online room: its dialog has named the core, so there is none to choose here. */
  online: boolean;
  onContinue: () => void;
  onStartFresh: () => void;
  /** Cancel, Escape, or after either choice. */
  onClose: () => void;
}

/** Native modal before Play. "Continue where you left off?": resume-point thumbnail + age,
 *  warnings, Continue / Start fresh; without a resume point "Play?". Both let the player
 *  choose the core, and the resume point shown is always the chosen core's. On a phone held sideways the thumbnail moves beside the text so
 *  the dialog fits the screen height. Focus starts on Continue, or on Start fresh when there are
 *  warnings (a resume would revert newer progress). A resume point the runner would
 *  refuse (`state-incompatible`) offers Start fresh only. Escape cancels. */
export function ResumeDialog({ gameId, online, onContinue, onStartFresh, onClose }: ResumeDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const continueRef = useRef<HTMLButtonElement>(null);
  const freshRef = useRef<HTMLButtonElement>(null);
  const { data: game } = useGameDetail(gameId);
  // In the cache already: Play read it before it opened this dialog.
  const { data: info } = useResumeInfo(gameId);
  const { data: others } = useOtherCoreStates(gameId);
  const switching = useCoreChoicePending();
  const available = info?.available ?? false;
  const warnings = info?.warnings ?? [];
  const hasWarnings = warnings.length > 0;
  const [startOnFresh] = useState(hasWarnings || !available);
  const canContinue = available && !warnings.includes("state-incompatible");
  const warningText = (warning: ResumeWarning) =>
    warning === "state-incompatible"
      ? `${info?.incompatibleReason ?? "This resume point does not fit the current core"} — cannot load`
      : WARNING_TEXT[warning];
  const thumbnail = useResolvedAsset(assetUrl(info?.thumbnailPath ?? null, info?.createdAt ?? null));
  const savedAt = info?.createdAt != null ? relativeTimeInSentence(info.createdAt) : null;

  useEffect(() => {
    dialogRef.current?.showModal();
    (startOnFresh ? freshRef : continueRef).current?.focus();
  }, [startOnFresh]);

  const choose = (action: () => void) => () => {
    action();
    onClose();
  };

  return (
    <dialog
      ref={dialogRef}
      onClose={onClose}
      aria-labelledby="resume-dialog-title"
      className="m-auto w-[min(480px,calc(100vw-32px))] phone:w-[min(480px,calc(100vw-42px))] short-landscape:w-[min(760px,calc(100vw-42px))] rounded-[14px] border border-border-strong bg-surface p-0 text-text backdrop:bg-black/60"
    >
      <div
        className={`flex flex-col gap-4 p-4 sm:p-7 phone:gap-f13 phone:p-f21 ${
          available ? "short-landscape:grid short-landscape:grid-cols-[auto_minmax(0,1fr)] short-landscape:content-center short-landscape:gap-x-f21" : ""
        }`}
      >
        <h2 id="resume-dialog-title" className="m-0 font-display text-[22px] font-semibold phone:text-phi-lg">
          {available ? "Continue" : "Play"} {game?.title ?? "this game"}?
        </h2>
        {available && (
          <div className="flex aspect-[8/7] max-h-[45dvh] items-center justify-center overflow-hidden rounded-card bg-black short-landscape:col-start-1 short-landscape:row-span-5 short-landscape:row-start-1 short-landscape:h-[calc(100dvh-72px)] short-landscape:max-h-none short-landscape:self-center">
            {thumbnail ? (
              <img src={thumbnail} alt="Where you left off" className="size-full object-contain [image-rendering:pixelated]" />
            ) : (
              <span className="text-sm text-muted">No preview</span>
            )}
          </div>
        )}
        {savedAt && <p className="m-0 text-sm text-text-soft">Resume point saved {savedAt}.</p>}
        {hasWarnings && (
          <ul role="alert" className="m-0 flex list-none flex-col gap-1 p-0 text-sm text-warning">
            {warnings.map((warning) => (
              <li key={warning}>{warningText(warning)}</li>
            ))}
          </ul>
        )}
        {!online && game && <CorePicker systemId={game.platformId} controlId="play-core" onLeave={onClose} />}
        {!online && !available && others?.map((states) => (
          <p key={states.coreName} className="m-0 text-sm text-text-soft">
            {keptStatesText(states)}
          </p>
        ))}
        <div className="grid grid-cols-2 items-center gap-2 sm:flex sm:justify-end sm:gap-3 phone:gap-f8 short-landscape:grid">
          <button
            ref={freshRef}
            type="button"
            disabled={switching}
            onClick={choose(onStartFresh)}
            className={`${BUTTON} ${canContinue ? "" : "col-span-2"} ${
              available ? "border border-border-strong bg-transparent text-text-soft hover:text-white" : "border-0 bg-accent-strong text-white hover:bg-accent"
            }`}
          >
            {available ? "Start fresh" : "Play"}
          </button>
          {canContinue && (
            <button ref={continueRef} type="button" disabled={switching} onClick={choose(onContinue)} className={`${BUTTON} border-0 bg-accent-strong text-white hover:bg-accent`}>
              Continue
            </button>
          )}
          <button type="button" onClick={onClose} className={`${BUTTON} col-span-2 border-0 bg-transparent font-semibold text-text-soft hover:text-white sm:order-first sm:mr-auto short-landscape:order-last short-landscape:mr-0`}>
            Cancel
          </button>
        </div>
        {available && <p className="m-0 text-xs text-muted short-landscape:hidden">Start fresh boots the game normally. Your in-game saves are kept.</p>}
      </div>
    </dialog>
  );
}
