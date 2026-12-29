// Which Data folder the web edition uses (Q1/Q2): browser storage (OPFS
// `nostyra-data/`, the default) or a folder the user picked — ideally the desktop
// app's, so both share saves/, config/ and system/. Switching to a folder copies
// the browser's files without overwriting anything there.
import { stickRule } from "../player/memory-stick-rule";
import { MemoryStickStore } from "../player/memory-stick-store";
import { gameFile, planCopyWithoutOverwrite } from "./data-folder-copy-plan";
import { DataDir } from "./data-dir";
import { SHARED_ROOTS, looksLikeDesktopDataFolder } from "./data-paths";
import { deleteFolder, getFolder, putFolder } from "./folder-handle-store";

const DATA_FOLDER_ID = "data";
const OPFS_DATA_DIR = "nostyra-data";

export interface DataFolderStatus {
  /** `browser` = OPFS; `folder` = a picked folder. */
  kind: "browser" | "folder";
  /** Picked folder name (the browser never reveals its full path). */
  name: string | null;
  /** The picked folder is a Nostyra desktop Data folder. */
  sharedWithDesktop: boolean;
  /** The picked folder needs a click to grant access again this visit. */
  needsAccess: boolean;
}

export interface SwitchResult {
  copied: number;
  /** Files kept as they are in the folder (not overwritten), relative paths. */
  conflicts: string[];
}

async function browserDir(): Promise<DataDir> {
  const root = await navigator.storage.getDirectory();
  return new DataDir(await root.getDirectoryHandle(OPFS_DATA_DIR, { create: true }));
}

/** The Data folder to read and write now (browser storage when the picked folder
 *  is not accessible this visit: nothing is written into the wrong place silently
 *  — callers check `status().needsAccess` and ask to reconnect first). */
export async function currentDataDir(): Promise<DataDir> {
  const stored = await getFolder(DATA_FOLDER_ID);
  if (stored && (await stored.handle.queryPermission({ mode: "readwrite" })) === "granted") {
    return new DataDir(stored.handle);
  }
  return browserDir();
}

export async function dataFolderStatus(): Promise<DataFolderStatus> {
  const stored = await getFolder(DATA_FOLDER_ID);
  if (!stored) return { kind: "browser", name: null, sharedWithDesktop: false, needsAccess: false };
  const granted = (await stored.handle.queryPermission({ mode: "readwrite" })) === "granted";
  const names = granted ? (await new DataDir(stored.handle).list()).map((entry) => entry.name) : [];
  return {
    kind: "folder",
    name: stored.name,
    sharedWithDesktop: looksLikeDesktopDataFolder(names),
    needsAccess: !granted,
  };
}

/** Shows the folder picker (in a click). `null` = cancelled — which is also what a
 *  folder Chrome refuses (AppData, Program Files…) ends as, after its own dialog. */
export async function pickDataFolder(): Promise<FileSystemDirectoryHandle | null> {
  if (!window.showDirectoryPicker) throw new Error("This browser cannot open folders (use Chrome or Edge).");
  try {
    return await window.showDirectoryPicker({ id: "nostyra-data", mode: "readwrite", startIn: "documents" });
  } catch (error) {
    if (error instanceof DOMException && error.name === "AbortError") return null;
    throw error;
  }
}

async function sharedFiles(dir: DataDir): Promise<string[]> {
  return (await Promise.all(SHARED_ROOTS.map((root) => dir.listFilesDeep(root)))).flat();
}

/** Uses `handle` as the Data folder after copying the browser's shared files into
 *  it without overwriting (the browser copy stays until cleared). */
export async function switchToFolder(handle: FileSystemDirectoryHandle): Promise<SwitchResult> {
  const from = await browserDir();
  const to = new DataDir(handle);
  const rule = await stickRule();
  for (const path of await sharedFiles(from)) {
    const file = gameFile(path);
    if (file?.path === rule.webWrite) await new MemoryStickStore(from, file.dir, rule).finishLast();
  }
  const plan = planCopyWithoutOverwrite(await sharedFiles(from), await sharedFiles(to), rule.saveOf);
  const sticks = new Map<string, string[]>();
  for (const path of plan.copy) {
    const stick = gameFile(path);
    if (stick && rule.saveOf(stick.path)) {
      sticks.set(stick.dir, [...(sticks.get(stick.dir) ?? []), stick.path]);
      continue;
    }
    const file = await from.readFile(path);
    if (file) await to.writeFile(path, file);
  }
  // All files of a save, or none.
  for (const [dir, paths] of sticks) {
    const files = await Promise.all(paths.map(async (path) => ({ path, time: 0, bytes: await from.readBytes(`${dir}/${path}`) })));
    await new MemoryStickStore(to, dir, rule).write(files.flatMap(({ bytes, ...file }) => (bytes ? [{ ...file, bytes }] : [])));
  }
  await putFolder({ id: DATA_FOLDER_ID, kind: "data", name: handle.name, handle, token: crypto.randomUUID() });
  return { copied: plan.copy.length, conflicts: plan.conflicts };
}

/** Back to browser storage: forgets the folder (its files and the browser copy stay). */
export async function useBrowserStorage(): Promise<void> {
  await deleteFolder(DATA_FOLDER_ID);
}

/** Deletes the browser copy of saves/config/system (only while a folder is used). */
export async function clearBrowserCopy(): Promise<void> {
  if (!(await getFolder(DATA_FOLDER_ID))) throw new Error("Browser storage is the Data folder in use.");
  const root = await navigator.storage.getDirectory();
  const dir = await root.getDirectoryHandle(OPFS_DATA_DIR, { create: true });
  for (const name of SHARED_ROOTS) {
    await dir.removeEntry(name, { recursive: true }).catch(() => undefined);
  }
}
