// Settings → Cloud saves and the Play path's sync step on the web (desktop
// commands/cloud_commands.rs, cloud_sync_commands.rs).
import type { CloudStatus, ConflictChoice } from "../../../api/tauri-commands-cloud";
import { commandError, constant, desktopOnly, type CommandTable } from "../web-command-table";
import { cloudFolder, forgetCloudFolder, keepCloudFolder, pickCloudFolder, pickedCloudFolder, syncFolders } from "./cloud-folders";
import { checkFolder, gameStatus, isSyncing, results, syncGame, syncLibrary, withoutSync } from "./cloud-jobs";
import { changeCloudSettings, cloudSettings } from "./cloud-settings";

async function cloudStatus(): Promise<CloudStatus> {
  const { provider, syncStates, syncOnStart } = await cloudSettings();
  const folder = provider === "off" ? null : await cloudFolder();
  const folders = provider === "off" ? null : await syncFolders(folder);
  const problem = folders && "problem" in folders ? folders.problem : null;
  return {
    provider,
    providerAvailable: true,
    googleDriveAvailable: false,
    accountLabel: folder?.name ?? null,
    signedIn: provider !== "off" && problem === null,
    needsSignIn: problem !== null,
    signInReason: problem,
    localFolder: folder?.name ?? "",
    syncStates,
    syncOnStart,
    syncing: isSyncing(),
    ...results.view(),
  };
}

async function setLocalFolder(ref: string): Promise<CloudStatus> {
  const folder = await pickedCloudFolder(ref);
  const folders = await syncFolders(folder);
  if ("problem" in folders) throw commandError("invalid", folders.problem);
  await checkFolder(folders);
  await withoutSync(async () => {
    await keepCloudFolder(folder);
    await changeCloudSettings({ provider: "local_folder" });
  });
  void syncLibrary().catch((error) => console.warn("cloud saves: first sync", error));
  return cloudStatus();
}

async function signOut(): Promise<CloudStatus> {
  await withoutSync(async () => {
    await changeCloudSettings({ provider: "off" });
    await forgetCloudFolder();
  });
  return cloudStatus();
}

export const cloudCommands: CommandTable = {
  cloud_status: () => cloudStatus(),
  pick_mobile_sync_tree: () => pickCloudFolder(),
  cloud_set_local_folder: ({ path }) => setLocalFolder(String(path)),
  cloud_sign_in: desktopOnly,
  cloud_confirm_android_account: desktopOnly,
  cloud_cancel_sign_in: constant(undefined),
  cloud_sign_out: () => signOut(),
  cloud_game_status: ({ gameId }) => gameStatus(Number(gameId)),
  cloud_sync_game: ({ gameId }) => syncGame(Number(gameId), { beforePlay: true, isUrgent: true }),
  cloud_resolve_conflict: ({ gameId, choice, beforePlay }) =>
    syncGame(Number(gameId), { beforePlay: beforePlay === true, choice: choice as ConflictChoice, isUrgent: beforePlay === true }),
  cloud_resolve_all: async ({ choice }) => void syncLibrary(choice as ConflictChoice, [...results.conflicts]),
  cloud_sync_now: async () => void syncLibrary(),
};
