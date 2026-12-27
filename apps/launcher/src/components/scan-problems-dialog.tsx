import { useEffect, useRef } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { queryKeys } from "../api/query-keys";
import type { ScanProblem } from "../api/tauri-events";
import { scanNotesText } from "../lib/scan-notes-text";

function useScanList(queryKey: typeof queryKeys.scanProblems | typeof queryKeys.scanNotes): ScanProblem[] {
  const { data = [] } = useQuery<ScanProblem[]>({ queryKey, queryFn: () => [], staleTime: Infinity });
  return data;
}

/** "Files not added" after a scan (opened from the scan notice's Details): each
 *  file with the reason it was not added (broken cue sheet, unknown disc, bad
 *  header…), then games that were added but miss something; copyable as text.
 *  Mounted once in the app shell. */
export function ScanProblemsHost() {
  const queryClient = useQueryClient();
  const { data: open = false } = useQuery<boolean>({
    queryKey: queryKeys.scanProblemsOpen,
    queryFn: () => false,
    staleTime: Infinity,
  });
  const problems = useScanList(queryKeys.scanProblems);
  const notes = useScanList(queryKeys.scanNotes);
  if (!open) return null;
  return (
    <ScanProblemsDialog
      problems={problems}
      notes={notes}
      onClose={() => queryClient.setQueryData(queryKeys.scanProblemsOpen, false)}
    />
  );
}

/** "Last scan: N files not added — Details" (Settings → ROM folders) while the last
 *  scan of this launcher run left problems or notes; nothing otherwise. */
export function LastScanProblemsLink() {
  const queryClient = useQueryClient();
  const problems = useScanList(queryKeys.scanProblems);
  const notes = useScanList(queryKeys.scanNotes);
  if (problems.length + notes.length === 0) return null;
  const parts = [
    problems.length > 0 && `${problems.length} ${problems.length === 1 ? "file" : "files"} not added`,
    notes.length > 0 && scanNotesText(notes.length),
  ];
  return (
    <p className={`m-0 text-xs ${problems.length > 0 ? "text-warning" : "text-text-soft"}`}>
      Last scan: {parts.filter(Boolean).join(", ")}{" "}
      <button
        type="button"
        onClick={() => queryClient.setQueryData(queryKeys.scanProblemsOpen, true)}
        className="cursor-pointer border-0 bg-transparent p-0 font-body text-xs font-bold text-link"
      >
        Details
      </button>
    </p>
  );
}

interface DialogProps {
  problems: ScanProblem[];
  notes: ScanProblem[];
  onClose: () => void;
}

function ScanProblemsDialog({ problems, notes, onClose }: DialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  useEffect(() => dialogRef.current?.showModal(), []);
  const text = [...problems, ...notes].map((p) => `${p.path}\n  ${p.reason}`).join("\n");

  return (
    <dialog
      ref={dialogRef}
      onClose={onClose}
      aria-labelledby="scan-problems-title"
      className="m-auto w-[min(720px,calc(100vw-48px))] rounded-[14px] border border-border-strong bg-surface p-0 text-text backdrop:bg-black/60"
    >
      <div className="flex flex-col gap-4 p-7">
        <h2 id="scan-problems-title" className="m-0 font-display text-[22px] font-semibold">
          {problems.length > 0 ? "Files not added" : "Games without their music"}
        </h2>
        {problems.length >= 100 && (
          <p className="m-0 text-xs text-muted">Showing the first 100 files; the log lists every one.</p>
        )}
        <div className="flex max-h-[50vh] flex-col gap-4 overflow-auto">
          <ScanList items={problems} />
          {problems.length > 0 && notes.length > 0 && (
            <h3 className="m-0 font-body text-sm font-bold text-text">Games without their music</h3>
          )}
          <ScanList items={notes} />
        </div>
        <div className="flex justify-end gap-3">
          <button
            type="button"
            onClick={() => void navigator.clipboard.writeText(text)}
            className="h-11 cursor-pointer rounded-control border border-border-strong bg-transparent px-4 font-body font-semibold text-text-soft hover:text-white"
          >
            Copy list
          </button>
          <button
            type="button"
            onClick={onClose}
            className="h-11 cursor-pointer rounded-control border-0 bg-accent-strong px-5 font-body font-bold text-white hover:bg-accent"
          >
            Close
          </button>
        </div>
      </div>
    </dialog>
  );
}

function ScanList({ items }: { items: ScanProblem[] }) {
  if (items.length === 0) return null;
  return (
    <ul className="m-0 flex list-none flex-col gap-3 p-0 text-sm">
      {items.map((item) => (
        <li key={item.path} className="flex flex-col gap-1">
          <span className="break-all text-text">{item.path}</span>
          <span className="text-text-soft">{item.reason}</span>
        </li>
      ))}
    </ul>
  );
}
