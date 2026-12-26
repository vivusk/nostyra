// The copies of the saves on a memory stick before another core plays the game, as the
// desktop makes them (crates/ipc-protocol memory_stick_backup.rs), in folders that both may
// use. A save is copied whole, once for each core. Its files first go under temporary names;
// only when all of them are there do they get their real ones, and an attempt that was
// interrupted is ended or removed at the next start.
//
// Import-free except for types (node --test); the rule for names is passed in.
import type { KeptFile } from "../../../player/core-module";
import type { StickFolder } from "./memory-stick-store";

export interface StickCopyRule {
  /** wasm `stick_save_key`. */
  saveOf(path: string): string | undefined;
  /** Name of a file's copy; undefined if it is not to be copied. */
  copyName(path: string): string | undefined;
  /** The save that a copy belongs to. */
  saveOfCopy(name: string): string | undefined;
}

const TEMPORARY = ".tmp";

/** `names`: the files directly in the save folder `dir`; `files`: those of its stick. Returns
 *  how many copies were made. */
export async function backUpStick(
  folder: Pick<StickFolder, "readFile" | "writeFile" | "remove">,
  dir: string,
  names: readonly string[],
  files: readonly KeptFile[],
  rule: StickCopyRule,
): Promise<number> {
  const copied = new Set(names.map((name) => rule.saveOfCopy(name)).filter((save) => save !== undefined));
  await endLastAttempt(folder, dir, names, copied, rule);
  const saves = new Map<string, { copy: string; bytes: Uint8Array }[]>();
  for (const { path, bytes } of files) {
    const [save, copy] = [rule.saveOf(path), rule.copyName(path)];
    if (save === undefined || copy === undefined || copied.has(save)) continue;
    saves.set(save, [...(saves.get(save) ?? []), { copy: `${dir}/${copy}`, bytes }]);
  }
  for (const save of saves.values()) {
    try {
      for (const { copy, bytes } of save) await folder.writeFile(copy + TEMPORARY, new Uint8Array(bytes));
    } catch (error) {
      // What stays here is removed by the next attempt.
      for (const { copy } of save) await folder.remove(copy + TEMPORARY).catch(() => undefined);
      throw error;
    }
    for (const { copy, bytes } of save) {
      await folder.writeFile(copy, new Uint8Array(bytes));
      await folder.remove(copy + TEMPORARY);
    }
  }
  return [...saves.values()].flat().length;
}

/** Temporary files beside a copy of the same save are complete, the copy itself may be only an
 *  empty new file; without one they are not. */
async function endLastAttempt(
  folder: Pick<StickFolder, "readFile" | "writeFile" | "remove">,
  dir: string,
  names: readonly string[],
  copied: ReadonlySet<string>,
  rule: StickCopyRule,
): Promise<void> {
  for (const name of names.filter((name) => name.endsWith(TEMPORARY))) {
    const copy = name.slice(0, -TEMPORARY.length);
    const save = rule.saveOfCopy(copy);
    if (save === undefined) continue;
    const file = copied.has(save) ? await folder.readFile(`${dir}/${name}`) : null;
    if (file) await folder.writeFile(`${dir}/${copy}`, file);
    await folder.remove(`${dir}/${name}`);
  }
}
