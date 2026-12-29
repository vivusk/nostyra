// When the web edition syncs: before and after a game, when the page opens, and on "Sync
// now" (desktop cloud_sync_jobs.rs, cloud_library_pass.rs). How is the business of the sync
// module in its worker.
import { EVENTS, type CloudPostSessionSyncEvent, type CloudSyncProgressEvent, type SessionEndedEvent } from "../../../api/tauri-events";
import type { ConflictChoice, GameCloudStatus, SyncGameResult } from "../../../api/tauri-commands-cloud";
import { activeGameId } from "../player/active-session";
import { commandError } from "../web-command-table";
import { emit, listen } from "../web-event-bus";
import { cloudFolder, syncFolders } from "./cloud-folders";
import type { SyncAnswer, SyncFolders, SyncRequest, SyncSession } from "./cloud-messages";
import { cloudSettings } from "./cloud-settings";
import { CloudResults } from "./cloud-status";
import { browserName } from "./device-name";
import { SyncQueue, type QueueAnswer } from "./sync-queue";
import { CORE_CHOICES, gameUnits, type UnitOfGames } from "./sync-units";

/** Play never waits longer for the cloud. */
const PRE_PLAY_BUDGET_MS = 15_000;

export const results = new CloudResults();
const queue = new SyncQueue(() => new Worker(new URL("./sync-worker.ts", import.meta.url), { type: "module" }));
let isPassRunning = false;
let lastSyncId = 0;
/** Counts the folders in use: work that began with others ends. */
let era = 0;
let isPaused = false;
/** Saves of a game that has ended are on their way. */
let uploads = 0;

const unixNow = () => Math.floor(Date.now() / 1000);
export const isSyncing = () => queue.isBusy || isPassRunning;

interface Account {
  era: number;
  session: SyncSession;
  folders: SyncFolders;
}

/** Null: cloud saves are off, or something is missing (`cloudStatus` says what). */
async function account(): Promise<Account | null> {
  const now = era;
  if (isPaused) return null;
  const settings = await cloudSettings();
  if (settings.provider === "off") return null;
  const cloud = await cloudFolder();
  const folders = await syncFolders(cloud);
  if ("problem" in folders || !cloud?.token) return null;
  return { era: now, folders, session: { accountId: cloud.token, deviceName: browserName(navigator), syncStates: settings.syncStates } };
}

/** `request` when nothing more urgent is running; null once `isAllowed` says no. */
async function runInBackground(request: SyncRequest, { folders, era: began }: Account, isAllowed = () => true): Promise<SyncAnswer | null> {
  while (began === era && isAllowed()) {
    const answer: QueueAnswer = await queue.run(request, folders);
    if (answer.kind !== "stopped") return answer;
  }
  return null;
}

function gameResult(answer: SyncAnswer | null): SyncGameResult {
  switch (answer?.kind) {
    case "synced":
      return { kind: "synced" };
    case "conflict":
    case "skipped":
      return answer;
    case "signIn":
      return { kind: "skipped", reason: "sign in again" };
    default:
      return { kind: "offline" };
  }
}

const isFree = ({ games }: UnitOfGames) => () => !games.includes(activeGameId() ?? -1);

/** One game: with a player waiting (`isUrgent`), or behind everything else. */
export async function syncGame(
  gameId: number,
  { beforePlay, choice = null, isUrgent }: { beforePlay: boolean; choice?: ConflictChoice | null; isUrgent: boolean },
): Promise<SyncGameResult> {
  const signedIn = await account();
  if (!signedIn) return { kind: "skipped", reason: "signed out" };
  const [of] = await gameUnits([gameId]);
  if (!of) return { kind: "skipped", reason: "no content id" };
  if (!isFree(of)()) return { kind: "skipped", reason: "in use" };
  const request: SyncRequest = { kind: "sync", session: signedIn.session, unit: of.unit, beforePlay, choice };
  if (signedIn.era !== era) return { kind: "skipped", reason: "in use" };
  const answer = isUrgent
    ? await queue.runUrgent(request, signedIn.folders, PRE_PLAY_BUDGET_MS)
    : await runInBackground(request, signedIn, isFree(of));
  const result = gameResult(answer);
  results.recordGame(of.games, result, unixNow());
  emit(EVENTS.cloudStatusChanged, { gameId });
  return result;
}

/** The whole library: what has changed, or with `choice` the games `only` names. */
export async function syncLibrary(choice: ConflictChoice | null = null, only?: number[]): Promise<void> {
  const signedIn = await account();
  if (!signedIn || isPassRunning) return;
  isPassRunning = true;
  try {
    await pass(signedIn, choice, only);
  } finally {
    isPassRunning = false;
    emit(EVENTS.cloudStatusChanged, {});
  }
}

async function pass(signedIn: Account, choice: ConflictChoice | null, only?: number[]): Promise<void> {
  const { session } = signedIn;
  let units = await gameUnits(only);
  if (!only) {
    units = [CORE_CHOICES, ...units];
    const answer = await runInBackground({ kind: "changed", session, units: units.map(({ unit }) => unit) }, signedIn);
    if (answer?.kind !== "changed") return results.recordPass({ isOffline: true, pending: units.length, problem: null }, unixNow());
    units = answer.units.map((place) => units[place]);
  }
  const total = units.length;
  let [pending, isOffline, problem] = [0, false, null as string | null];
  for (const [done, of] of units.entries()) {
    emit<CloudSyncProgressEvent>(EVENTS.cloudSyncProgress, { done, total });
    const request: SyncRequest = { kind: "sync", session, unit: of.unit, beforePlay: false, choice };
    const answer = isOffline ? null : await runInBackground(request, signedIn, isFree(of));
    if (signedIn.era !== era) return;
    if (answer?.kind !== "synced" && answer?.kind !== "conflict") pending += 1;
    if (answer === null) continue; // its game is running, or the cloud is gone
    const result = gameResult(answer);
    results.recordGame(of.games, result, unixNow());
    if (result.kind === "offline") isOffline = true;
    if (result.kind === "skipped") problem = result.reason;
    if (of === CORE_CHOICES && answer.kind === "synced" && answer.changedHere) emit(EVENTS.coreChoicesChanged, {});
  }
  results.recordPass({ isOffline, pending, problem }, unixNow());
  emit<CloudSyncProgressEvent>(EVENTS.cloudSyncProgress, { done: total, total });
}

/** The choice of a core goes to the other devices at once. */
export async function syncCoreChoices(): Promise<void> {
  const signedIn = await account();
  if (!signedIn) return;
  await runInBackground({ kind: "sync", session: signedIn.session, unit: CORE_CHOICES.unit, beforePlay: false, choice: null }, signedIn);
}

async function syncAfterGame(gameId: number): Promise<void> {
  if (!(await account())) return;
  const syncId = ++lastSyncId;
  const report = (result: SyncGameResult | null) =>
    emit<CloudPostSessionSyncEvent>(EVENTS.cloudPostSessionSync, { gameId, syncId, result });
  report(null);
  uploads += 1;
  try {
    report(await syncGame(gameId, { beforePlay: false, isUrgent: false }));
  } catch (error) {
    report({ kind: "skipped", reason: String(error) });
  } finally {
    uploads -= 1;
  }
}

/** The chip on a game. */
export async function gameStatus(gameId: number): Promise<GameCloudStatus> {
  const signedIn = await account();
  const [of] = signedIn ? await gameUnits([gameId]) : [];
  if (!signedIn || !of) return { state: "off", error: null };
  const known = results.chip(gameId);
  if (known) return known;
  const answer = await runInBackground({ kind: "pending", session: signedIn.session, unit: of.unit }, signedIn, isFree(of));
  return { state: answer?.kind === "pending" && !answer.pending ? "synced" : "pending", error: null };
}

/** Changes the folders by `action` with no sync under way: one that mixed the files of a
 *  folder with the notes about another would take saves for deleted. */
export async function withoutSync<T>(action: () => Promise<T>): Promise<T> {
  era += 1;
  isPaused = true;
  try {
    await queue.clear();
    return await action();
  } finally {
    isPaused = false;
    results.clear();
    emit(EVENTS.cloudStatusChanged, {});
    void syncOnStart().catch((error) => console.warn("cloud saves: not synced", error));
  }
}

/** Before a game reads its saves: nothing may be putting files there. */
export const clearForPlay = () => queue.clear();

export function startCloudSaves(): void {
  const warn = (what: string) => (error: unknown) => console.warn(`cloud saves: ${what}`, error);
  void listen<SessionEndedEvent>(EVENTS.sessionEnded, ({ payload }) => void syncAfterGame(payload.gameId).catch(warn("not synced after the game")));
  // The desktop app holds its window for this; a page can only ask.
  window.addEventListener("beforeunload", (event) => uploads > 0 && event.preventDefault());
  void syncOnStart().catch(warn("not synced at the start"));
}

/** When the page opens, or once it may open its folders again. */
export async function syncOnStart(): Promise<void> {
  if ((await cloudSettings()).syncOnStart) await syncLibrary();
}

/** Rejects when the folder cannot be written. */
export async function checkFolder(folders: SyncFolders): Promise<void> {
  const answer = await queue.run({ kind: "check" }, folders);
  if (answer.kind !== "ready") throw commandError("invalid", answer.kind === "skipped" ? answer.reason : "Nostyra cannot reach the folder.");
}
