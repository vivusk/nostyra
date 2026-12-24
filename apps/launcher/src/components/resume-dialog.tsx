import { useEffect, useRef } from "react";
import type { ResumeInfo, ResumeWarning } from "../api/tauri-commands-gameplay";
import { useGameDetail } from "../hooks/use-game-detail-queries";
import { assetUrl, useResolvedAsset } from "../lib/asset-url";
import { relativeTimeInSentence } from "../lib/relative-time";

const WARNING_TEXT: Record<Exclude<ResumeWarning, "state-incompatible">, string> = {
  "sram-newer": "Your in-game save is newer than this resume point",
  "patch-changed": "The ROM patch changed",
  "core-version-changed": "Core version changed",
};

const BUTTON = "h-11 cursor-pointer rounded-control px-3 text-sm font-body font-bold whitespace-nowrap sm:px-5 sm:text-base";

interface ResumeDialogProps {
  gameId: number;
  info: ResumeInfo;
  onContinue: () => void;
  onStartFresh: () => void;
  /** Cancel, Escape, or after either choice. */
  onClose: () => void;
}

/** Native modal "Continue where you left off?": resume-point thumbnail + age, warnings,
 *  Continue / Start fresh. On a phone held sideways the thumbnail moves beside the text so
 *  the dialog fits the screen height. Focus starts on Continue, or on Start fresh when there are
 *  warnings (a resume would revert newer progress). A resume point the runner would
 *  refuse (`state-incompatible`) offers Start fresh only. Escape cancels. */
export function ResumeDialog({ gameId, info, onContinue, onStartFresh, onClose }: ResumeDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const continueRef = useRef<HTMLButtonElement>(null);
  const freshRef = useRef<HTMLButtonElement>(null);
  const { data: game } = useGameDetail(gameId);
  const hasWarnings = info.warnings.length > 0;
  const incompatible = info.warnings.includes("state-incompatible");
  const warningText = (warning: ResumeWarning) =>
    warning === "state-incompatible"
      ? `${info.incompatibleReason ?? "This resume point does not fit the current core"} — cannot load`
      : WARNING_TEXT[warning];
  const thumbnail = useResolvedAsset(assetUrl(info.thumbnailPath, info.createdAt));
  const savedAt = info.createdAt !== null ? relativeTimeInSentence(info.createdAt) : null;

  useEffect(() => {
    dialogRef.current?.showModal();
    (hasWarnings ? freshRef : continueRef).current?.focus();
  }, [hasWarnings]);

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
      <div className="flex flex-col gap-4 p-4 sm:p-7 phone:gap-f13 phone:p-f21 short-landscape:grid short-landscape:grid-cols-[auto_minmax(0,1fr)] short-landscape:content-center short-landscape:gap-x-f21">
        <h2 id="resume-dialog-title" className="m-0 font-display text-[22px] font-semibold phone:text-phi-lg">
          Continue {game?.title ?? "this game"}?
        </h2>
        <div className="flex aspect-[8/7] items-center justify-center overflow-hidden rounded-card bg-black short-landscape:col-start-1 short-landscape:row-span-6 short-landscape:row-start-1 short-landscape:h-[calc(100dvh-72px)] short-landscape:self-center">
          {thumbnail ? (
            <img src={thumbnail} alt="Where you left off" className="size-full object-contain [image-rendering:pixelated]" />
          ) : (
            <span className="text-sm text-muted">No preview</span>
          )}
        </div>
        {savedAt && <p className="m-0 text-sm text-text-soft">Resume point saved {savedAt}.</p>}
        {hasWarnings && (
          <ul role="alert" className="m-0 flex list-none flex-col gap-1 p-0 text-sm text-warning">
            {info.warnings.map((warning) => (
              <li key={warning}>{warningText(warning)}</li>
            ))}
          </ul>
        )}
        <div className="grid grid-cols-2 items-center gap-2 sm:flex sm:justify-end sm:gap-3 phone:gap-f8 short-landscape:grid">
          <button
            ref={freshRef}
            type="button"
            onClick={choose(onStartFresh)}
            className={`${BUTTON} ${incompatible ? "col-span-2" : ""} border border-border-strong bg-transparent text-text-soft hover:text-white`}
          >
            Start fresh
          </button>
          {!incompatible && (
            <button ref={continueRef} type="button" onClick={choose(onContinue)} className={`${BUTTON} border-0 bg-accent-strong text-white hover:bg-accent`}>
              Continue
            </button>
          )}
          <button type="button" onClick={onClose} className={`${BUTTON} col-span-2 border-0 bg-transparent font-semibold text-text-soft hover:text-white sm:order-first sm:mr-auto short-landscape:order-last short-landscape:mr-0`}>
            Cancel
          </button>
        </div>
        <p className="m-0 text-xs text-muted">Start fresh boots the game normally. Your in-game saves are kept.</p>
      </div>
    </dialog>
  );
}
