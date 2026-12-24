// Play ran with the default core because the chosen one is not available here: says so.
// The backend sends the event once per system and core in one run of the app.
import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { queryKeys } from "../api/query-keys";
import { EVENTS, type CoreFallbackNoticeEvent } from "../api/tauri-events";
import { listen } from "../backend";
import { useErrorToast } from "../components/error-toast";
import { fallbackNoticeText } from "../lib/core-choice-text";

export function useCoreFallbackNotice() {
  const queryClient = useQueryClient();
  const { showStatus } = useErrorToast();
  useEffect(() => {
    const subscription = listen<CoreFallbackNoticeEvent>(EVENTS.coreFallbackNotice, ({ payload }) => {
      // Stays until dismissed: the game window opens over the launcher right now. Keyed by
      // the cores, so systems that share them do not stack the same text.
      showStatus(`core-fallback-${payload.wantedName}-${payload.usedName}`, fallbackNoticeText(payload), {
        tone: "notice",
        autoHideMs: null,
      });
      // The core may have gone missing since these were read.
      void queryClient.invalidateQueries({ queryKey: queryKeys.coreChoices });
      void queryClient.invalidateQueries({ queryKey: queryKeys.gameRoot });
    });
    return () => void subscription.then((unlisten) => unlisten());
  }, [queryClient, showStatus]);
}
