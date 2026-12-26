// Moving from browser storage to a real Data folder (Q2): every shared file is
// copied unless the target already has it — existing files are never overwritten
// (the desktop's saves win) and are listed as conflicts. A save on a memory stick is several
// files, which are copied or left together. Pure planner.

export interface CopyPlan {
  /** Relative paths to copy. */
  copy: string[];
  /** Relative paths present on both sides (kept as they are in the target). */
  conflicts: string[];
}

/** A file in the save folder of a game: `saves/<system>/<entry>`, and the path below it. */
export function gameFile(path: string): { dir: string; path: string } | null {
  const [, dir, rest] = /^(saves\/[^/]+\/[^/]+)\/(.+)$/.exec(path) ?? [];
  return rest ? { dir, path: rest } : null;
}

/** Plans the copy of `source` files into a folder that already has `target` files. `saveOf`:
 *  the save on a memory stick that a file in a save folder belongs to (`StickRule`). */
export function planCopyWithoutOverwrite(
  source: readonly string[],
  target: readonly string[],
  saveOf: (path: string) => string | undefined,
): CopyPlan {
  const unitOf = (path: string) => {
    const file = gameFile(path);
    const save = file && saveOf(file.path);
    return save ? `${file.dir}/${save}` : path;
  };
  const existing = new Set(target.map(unitOf));
  const copy: string[] = [];
  const conflicts: string[] = [];
  for (const path of [...source].sort()) {
    (existing.has(unitOf(path)) ? conflicts : copy).push(path);
  }
  return { copy, conflicts };
}
