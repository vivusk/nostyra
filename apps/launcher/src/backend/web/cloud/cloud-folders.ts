// The folders of a sync: the Data folder, the folder to sync with, and where this browser
// notes what it has synced. The notes belong to one Data folder: with those of another, saves
// that were never there would look deleted, and the sync would delete them everywhere.
import { currentDataDir, dataFolderStatus } from "../fs/data-folder";
import { deleteFolder, getFolder, putFolder, type StoredFolder } from "../fs/folder-handle-store";
import { permissionOf } from "../fs/folder-permissions";
import { commandError } from "../web-command-table";
import type { SyncFolders } from "./cloud-messages";

const CLOUD_FOLDER_ID = "cloud";
const DATA_FOLDER_ID = "data";
const NOTES_DIR = "nostyra-cloud";
const BROWSER_NOTES = "browser";
const PICK_REF = "web-cloud-pick:";
let picked: { ref: string; handle: FileSystemDirectoryHandle } | null = null;

/** The folder picker (in a click); the ref `useCloudFolder` takes, or null when cancelled. */
export async function pickCloudFolder(): Promise<string | null> {
  if (!window.showDirectoryPicker) throw commandError("unsupported", "This browser cannot open folders. Use Chrome or Edge on a computer.");
  try {
    const handle = await window.showDirectoryPicker({ mode: "readwrite", id: "nostyra-cloud" });
    picked = { ref: `${PICK_REF}${crypto.randomUUID()}`, handle };
    return picked.ref;
  } catch (error) {
    if (error instanceof DOMException && error.name === "AbortError") return null;
    throw error;
  }
}

export const cloudFolder = () => getFolder(CLOUD_FOLDER_ID);

/** The picked folder, not in use yet. Picking the one in use again keeps what is known of it. */
export async function pickedCloudFolder(ref: string): Promise<StoredFolder> {
  if (picked?.ref !== ref) throw commandError("invalid", "Choose the folder again.");
  const { handle } = picked;
  const { handle: data } = await dataFolder();
  if (await data?.resolve(handle)) throw commandError("invalid", "Choose a folder outside Nostyra's data folder.");
  const old = await cloudFolder();
  const isSame = old !== null && (await old.handle.isSameEntry(handle));
  return { id: CLOUD_FOLDER_ID, kind: "cloud", name: handle.name, handle, token: isSame ? old.token : crypto.randomUUID() };
}

export const keepCloudFolder = (folder: StoredFolder) => putFolder(folder);
export const forgetCloudFolder = () => deleteFolder(CLOUD_FOLDER_ID);

/** The picked Data folder; `handle` null = browser storage. */
async function dataFolder(): Promise<{ handle: FileSystemDirectoryHandle | null; notes: string }> {
  const stored = await getFolder(DATA_FOLDER_ID);
  if (!stored) return { handle: null, notes: BROWSER_NOTES };
  // Folders picked before there were cloud saves have no token.
  if (!stored.token) await putFolder({ ...stored, token: (stored.token = crypto.randomUUID()) });
  return { handle: stored.handle, notes: stored.token };
}

/** All folders with access to them, or why there is none. */
export async function syncFolders(cloud: StoredFolder | null): Promise<SyncFolders | { problem: string }> {
  if (!cloud) return { problem: "Choose the folder to sync with." };
  if ((await permissionOf(cloud.handle, "readwrite")) !== "granted") {
    return { problem: "Your browser asks again before it opens the folder. Use “Reconnect”." };
  }
  if ((await dataFolderStatus()).needsAccess) return { problem: "Nostyra cannot reach your Data folder. Use “Reconnect”." };
  const { notes } = await dataFolder();
  const data = (await currentDataDir()).root;
  const browser = await navigator.storage.getDirectory();
  const allNotes = await browser.getDirectoryHandle(NOTES_DIR, { create: true });
  const backups = await data.getDirectoryHandle("cloud", { create: true });
  return {
    data,
    notes: await allNotes.getDirectoryHandle(notes, { create: true }),
    backups: await backups.getDirectoryHandle("backups", { create: true }),
    cloud: cloud.handle,
  };
}

/** The saves of the browser storage are gone: so are the notes about them. */
export async function forgetBrowserNotes(): Promise<void> {
  const browser = await navigator.storage.getDirectory();
  const allNotes = await browser.getDirectoryHandle(NOTES_DIR, { create: true });
  await allNotes.removeEntry(BROWSER_NOTES, { recursive: true }).catch((error) => {
    if (!(error instanceof DOMException) || error.name !== "NotFoundError") throw error;
  });
}
