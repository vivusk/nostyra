import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { queryKeys } from "../api/query-keys";
import { commands, errorMessage, type Game } from "../api/tauri-commands";
import { useDeleteGame } from "../hooks/use-library-queries";

interface DeleteGameDialogProps {
  game: Game;
  onClose: () => void;
  onDeleted: () => void;
}

export function DeleteGameDialog({ game, onClose, onDeleted }: DeleteGameDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const [deleteSaves, setDeleteSaves] = useState(false);
  const preview = useQuery({
    queryKey: queryKeys.deleteGameRomPaths(game.id),
    queryFn: () => commands.deleteGameRomPaths(game.id),
    networkMode: "always",
    gcTime: 0,
    refetchOnMount: "always",
    refetchOnWindowFocus: false,
    retry: false,
  });
  const deletion = useDeleteGame();
  const paths = preview.data ?? [game.romPath];
  const error = deletion.error ?? preview.error;
  const fileLabel = paths.length === 1 ? "file" : "files";

  useEffect(() => {
    dialogRef.current?.showModal();
    cancelRef.current?.focus();
  }, []);

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="delete-game-title"
      aria-describedby="delete-game-warning"
      onCancel={(event) => {
        if (deletion.isPending) event.preventDefault();
      }}
      onClose={onClose}
      className="m-auto w-[min(480px,calc(100vw-48px))] rounded-[14px] border border-border-strong bg-surface p-0 text-text backdrop:bg-black/60"
    >
      <div className="flex flex-col gap-4 p-7">
        <h2 id="delete-game-title" className="m-0 font-display text-[22px] font-semibold">
          Delete game?
        </h2>
        <p id="delete-game-warning" className="m-0 leading-relaxed text-text-soft">
          The ROM {fileLabel} for <strong>{game.title}</strong> will be permanently deleted from disk
          {game.missing ? " if present" : ""}. This bypasses the Trash and cannot be undone.
          An empty game subfolder will also be deleted.
        </p>
        <ul
          aria-label="ROM files"
          aria-busy={preview.isFetching}
          className="m-0 flex max-h-48 list-none flex-col gap-1.5 overflow-y-auto rounded-control bg-surface-raised px-3.5 py-2.5 text-sm break-all text-text-soft"
        >
          {paths.map((path) => <li key={path}>{path}</li>)}
        </ul>
        <label className="flex cursor-pointer items-center gap-3 text-sm">
          <input
            type="checkbox"
            checked={deleteSaves}
            disabled={deletion.isPending}
            onChange={(event) => setDeleteSaves(event.target.checked)}
            className="size-4 accent-accent"
          />
          Also delete save data
        </label>
        {deleteSaves && <p className="m-0 text-sm text-muted">Cloud copies and saves shared with other library entries stay available.</p>}
        {error && <p role="alert" className="m-0 text-sm text-danger">{errorMessage(error)}</p>}
        <div className="flex justify-end gap-3">
          <button
            ref={cancelRef}
            type="button"
            onClick={() => dialogRef.current?.close()}
            disabled={deletion.isPending}
            className="h-11 cursor-pointer rounded-control border-0 bg-transparent px-4 font-body font-semibold text-text-soft hover:text-white disabled:cursor-default disabled:opacity-50"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => deletion.mutate({ gameId: game.id, deleteSaves, expectedRomPaths: paths }, { onSuccess: onDeleted })}
            disabled={deletion.isPending || preview.isFetching || !preview.isSuccess}
            className="h-11 cursor-pointer rounded-control border-0 bg-danger-strong px-5 font-body font-bold text-white hover:bg-danger-hover disabled:cursor-default disabled:opacity-50"
          >
            {deletion.isPending ? "Deleting…" : preview.isFetching ? "Checking files…" : "Delete"}
          </button>
        </div>
      </div>
    </dialog>
  );
}
