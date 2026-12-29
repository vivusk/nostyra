// Subscribes once (in AppShell) to every backend event and folds it into the
// TanStack Query cache, so components only read queries.
import { scanErrorLabels } from "../lib/rom-folder-label";
import { throttled } from "../lib/throttled";
import { useEffect } from "react";
import { capabilities, edition, listen, type Unlisten } from "../backend";
import { useQueryClient } from "@tanstack/react-query";
import {
  EVENTS,
  type ArtworkFinishedEvent,
  type ArtworkProgressEvent,
  type ArtworkUpdatedEvent,
  type CloudPostSessionSyncEvent,
  type CloudStatusChangedEvent,
  type CloudSyncProgressEvent,
  type CoreDownloadFinishedEvent,
  type CoreDownloadProgressEvent,
  type GameReadProgressEvent,
  type ScanFinishedEvent,
  type ScanProgressEvent,
  type SessionEndedEvent,
  type SessionEvent,
} from "../api/tauri-events";
import { queryKeys, type GameSessionState } from "../api/query-keys";
import { useErrorToast } from "../components/error-toast";
import { refreshAccountViews } from "./use-achievements-queries";
import { refreshCoreChoiceViews } from "./use-core-choices";
import { openCloudConflict, refreshCloudViews } from "./use-cloud-queries";
import { commands, type SetupState } from "../api/tauri-commands";
import { deviceNoun } from "../lib/platform-flags";
import { scanNotesText } from "../lib/scan-notes-text";
import { cloudCommands } from "../api/tauri-commands-cloud";
import { useCreateBugReport } from "./use-bug-report";
import { endNetplayLobby, subscribeNetplayEvents } from "./use-netplay-session";

export function useBackendEventSync() {
  const queryClient = useQueryClient();
  const { showError, showNotice, showStatus } = useErrorToast();
  // `mutate` is stable across renders: safe as an effect dependency.
  const { mutate: createBugReport } = useCreateBugReport();

  useEffect(() => {
    const refreshLibrary = () => {
      for (const key of [queryKeys.gamesRoot, queryKeys.summary, queryKeys.setup, queryKeys.home, queryKeys.genres]) {
        void queryClient.invalidateQueries({ queryKey: key });
      }
    };
    // Covers arrive one game at a time: refresh lists at most every 500 ms.
    const refreshArtworkLists = throttled(500, () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.gamesRoot });
      void queryClient.invalidateQueries({ queryKey: queryKeys.home });
    });
    // Games of a running scan, and titles known once a game has been read whole.
    const refreshLibrarySoon = throttled(1_000, refreshLibrary);
    let disposed = false;
    const setSession = (value: GameSessionState | null) =>
      queryClient.setQueryData(queryKeys.session, value);

    // Cloud saves: pass progress, status refresh, the conflict prompts after a pass
    // (≥ 2 → bulk dialog, 1 → notice with Resolve) and the close-wait notice.
    // `skipIfSyncing`: the startup pass may have ended before these listeners existed
    // (its events are lost), so on mount the status is read once; a pass still running
    // reports its own end through the live events.
    const conflictMessage = (setup?: SetupState) =>
      `Saves differ between ${deviceNoun(edition, setup)} and the cloud`;
    const promptConflicts = (skipIfSyncing: boolean) => {
      void cloudCommands.status().then(async (status) => {
        queryClient.setQueryData(queryKeys.cloudStatus, status);
        if (disposed || (skipIfSyncing && status.syncing)) return;
        const games = status.conflictGames;
        if (games.length >= 2) queryClient.setQueryData(queryKeys.cloudBulkPrompt, games);
        else if (games.length === 1) {
          const setup = await queryClient.ensureQueryData({
            queryKey: queryKeys.setup,
            queryFn: commands.getSetupState,
          }).catch(() => undefined);
          if (disposed) return;
          showNotice(conflictMessage(setup), {
            label: "Resolve",
            onClick: () => void openCloudConflict(queryClient, { showError, showNotice }, games[0]),
          });
        }
      }, (error) => console.warn("cloud status after a pass failed", error));
    };
    const cloudSubscriptions = () => [
      listen<CloudSyncProgressEvent>(EVENTS.cloudSyncProgress, (e) => {
        queryClient.setQueryData(queryKeys.cloudPassProgress, e.payload);
      }),
      listen<CloudStatusChangedEvent>(EVENTS.cloudStatusChanged, (e) => {
        refreshCloudViews(queryClient);
        const pass = queryClient.getQueryData<CloudSyncProgressEvent | null>(queryKeys.cloudPassProgress);
        if (e.payload?.gameId !== undefined || !pass || pass.done < pass.total) return;
        queryClient.setQueryData(queryKeys.cloudPassProgress, null);
        promptConflicts(false);
      }),
      listen<CloudPostSessionSyncEvent>(EVENTS.cloudPostSessionSync, ({ payload }) => {
        const { gameId, syncId, result } = payload;
        const key = `cloud-sync-${syncId}`;
        const autoHideMs = 5_000;
        if (result === null) {
          showStatus(key, "Syncing saves…", { tone: "notice", autoHideMs: null });
          return;
        }
        if (result.kind === "synced") {
          showStatus(key, "Saves synced", { tone: "notice", autoHideMs });
        } else if (result.kind === "conflict") {
          showStatus(key, conflictMessage(queryClient.getQueryData<SetupState>(queryKeys.setup)), {
            tone: "notice",
            autoHideMs,
            action: {
              label: "Resolve",
              onClick: () => void openCloudConflict(queryClient, { showError, showNotice }, gameId),
            },
          });
        } else {
          const reason = result.kind === "offline" ? "cloud unavailable" : result.reason;
          showStatus(key, `Saves not synced (${reason})`, { tone: "error", autoHideMs });
        }
      }),
      // Another device's choice arrived with a sync.
      listen(EVENTS.coreChoicesChanged, () => void refreshCoreChoiceViews(queryClient)),
      listen(EVENTS.cloudClosingWait, () => {
        queryClient.setQueryData(queryKeys.cloudClosingWait, true);
      }),
    ];

    const subscriptions: Promise<Unlisten>[] = [
      listen<ScanProgressEvent>(EVENTS.scanProgress, (e) => {
        queryClient.setQueryData(queryKeys.scanProgress, e.payload);
        refreshLibrarySoon.run();
      }),
      listen<GameReadProgressEvent>(EVENTS.gameReadProgress, (e) => {
        queryClient.setQueryData(queryKeys.gameRead, e.payload);
      }),
      listen<SessionEvent>(EVENTS.gameReadEnded, () => {
        queryClient.setQueryData(queryKeys.gameRead, null);
      }),
      listen<SessionEvent>(EVENTS.gameIdentified, (e) => {
        refreshLibrarySoon.run();
        const { gameId } = e.payload;
        for (const key of [
          queryKeys.game(gameId),
          queryKeys.saveStates(gameId),
          queryKeys.resumeInfo(gameId),
          queryKeys.gameplayConfig(gameId),
          queryKeys.gameAchievements(gameId),
          queryKeys.cloudGameStatus(gameId),
        ]) {
          void queryClient.invalidateQueries({ queryKey: key });
        }
      }),
      listen<ScanFinishedEvent>(EVENTS.scanFinished, (e) => {
        queryClient.setQueryData(queryKeys.scanProgress, null);
        refreshLibrary();
        if (e.payload.error) showError("Library scan failed", scanErrorLabels(e.payload.error));
        const notAdded = e.payload.failedFiles;
        const notes = e.payload.notes;
        queryClient.setQueryData(queryKeys.scanProblems, e.payload.failures);
        queryClient.setQueryData(queryKeys.scanNotes, notes);
        const details = {
          label: "Details",
          onClick: () => queryClient.setQueryData(queryKeys.scanProblemsOpen, true),
        };
        if (notAdded > 0) {
          showNotice(`${notAdded} ${notAdded === 1 ? "file" : "files"} not added`, details);
        } else if (notes.length > 0 && e.payload.added > 0) {
          // Only when games are new: these play, and the same notes come with every scan.
          showNotice(scanNotesText(notes.length), details);
        }
        const moved = e.payload.relinked;
        if (moved > 0) {
          showNotice(`${moved} moved or renamed ${moved === 1 ? "game kept its" : "games kept their"} history`);
        }
        const desktopOnly = e.payload.desktopOnly ?? 0;
        if (desktopOnly > 0) {
          showNotice(`${desktopOnly} ${desktopOnly === 1 ? "game needs" : "games need"} the desktop app`);
        }
      }),
      listen<CoreDownloadProgressEvent>(EVENTS.coreDownloadProgress, (e) => {
        queryClient.setQueryData(queryKeys.coreDownload, e.payload);
      }),
      listen<CoreDownloadFinishedEvent>(EVENTS.coreDownloadFinished, (e) => {
        queryClient.setQueryData(queryKeys.coreDownload, null);
        void queryClient.invalidateQueries({ queryKey: queryKeys.coreStatus });
        void queryClient.invalidateQueries({ queryKey: queryKeys.setup });
        if (e.payload.error) showError("Core download failed", e.payload.error);
      }),
      listen<SessionEvent>(EVENTS.sessionStarted, (e) => {
        setSession({ gameId: e.payload.gameId, phase: "playing" });
      }),
      listen<SessionEvent>(EVENTS.sessionLaunchTimeout, (e) => {
        // Stop showing "Launching…"; the session still ends on process exit.
        setSession({ gameId: e.payload.gameId, phase: "playing" });
      }),
      listen<SessionEndedEvent>(EVENTS.sessionEnded, (e) => {
        setSession(null);
        refreshLibrary();
        void queryClient.invalidateQueries({ queryKey: queryKeys.game(e.payload.gameId) });
        // The runner may have saved states or (pause menu) gameplay settings.
        void queryClient.invalidateQueries({ queryKey: queryKeys.saveStates(e.payload.gameId) });
        // A clean exit writes a new resume point (auto.*).
        void queryClient.invalidateQueries({ queryKey: queryKeys.resumeInfo(e.payload.gameId) });
        void queryClient.invalidateQueries({ queryKey: queryKeys.gameplayConfigRoot });
        void queryClient.invalidateQueries({ queryKey: queryKeys.gameAchievements(e.payload.gameId) });
        const error = e.payload.error;
        // An online session's early end is explained by the lobby dialog instead.
        const online = capabilities.netplay && endNetplayLobby(queryClient);
        // Game errors offer a bug-report zip (logs of this session included; the web
        // edition has no log files).
        if (error && !(online && error.kind === "netplay")) {
          const report = capabilities.logs ? { label: "Create bug report", onClick: () => createBugReport() } : undefined;
          showError(error.message, error.detail, report);
        }
      }),
      listen<SessionEvent>(EVENTS.achievementsChanged, (e) => {
        void queryClient.invalidateQueries({ queryKey: queryKeys.gameAchievements(e.payload.gameId) });
      }),
      listen(EVENTS.raLoggedOut, () => {
        refreshAccountViews(queryClient);
        showNotice("RetroAchievements login expired. Log in again in Settings.");
      }),
      listen<ArtworkProgressEvent>(EVENTS.artworkProgress, (e) => {
        queryClient.setQueryData(queryKeys.artworkProgress, e.payload);
      }),
      listen<ArtworkUpdatedEvent>(EVENTS.artworkUpdated, (e) => {
        void queryClient.invalidateQueries({ queryKey: queryKeys.game(e.payload.gameId) });
        refreshArtworkLists.run();
      }),
      listen<ArtworkFinishedEvent>(EVENTS.artworkFinished, (e) => {
        queryClient.setQueryData(queryKeys.artworkProgress, null);
        void queryClient.invalidateQueries({ queryKey: queryKeys.artworkCacheStats });
        void queryClient.invalidateQueries({ queryKey: queryKeys.setup });
        // Offline / dead network ends quietly (transient > 0, no error).
        if (e.payload.error) showError("Artwork fetch failed", e.payload.error);
      }),
    ];
    if (capabilities.netplay) subscriptions.push(subscribeNetplayEvents(queryClient));
    if (capabilities.cloudSaves) {
      const cloud = cloudSubscriptions();
      subscriptions.push(...cloud);
      void Promise.all(cloud).then(() => !disposed && promptConflicts(true), () => undefined);
    }
    return () => {
      disposed = true;
      refreshArtworkLists.cancel();
      refreshLibrarySoon.cancel();
      for (const subscription of subscriptions) {
        void subscription.then((unlisten) => unlisten());
      }
    };
  }, [queryClient, showError, showNotice, showStatus, createBugReport]);
}
