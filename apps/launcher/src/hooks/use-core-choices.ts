// The core that plays each system: the choices (Settings → Emulator cores), storing one,
// and the save states other cores have kept for a game.
import { useIsMutating, useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { queryKeys } from "../api/query-keys";
import { errorMessage } from "../api/tauri-commands";
import { artworkCommands } from "../api/tauri-commands-artwork";
import { coreChoiceCommands, type SystemCoreChoice } from "../api/tauri-commands-core-choice";
import { useErrorToast } from "../components/error-toast";
import { offersCores } from "../lib/core-choice-text";
import type { CoreFacts } from "./use-play-game";

export function useCoreChoices() {
  return useQuery({ queryKey: queryKeys.coreChoices, queryFn: coreChoiceCommands.getCoreChoices });
}

/** The choice of one system; undefined while loading and for a system with one core only. */
export function useCoreChoice(systemId: string | undefined): SystemCoreChoice | undefined {
  return useCoreChoices().data?.find((choice) => choice.systemId === systemId);
}

/** What the Play decision needs to know about the cores of a game's system, read now. */
export async function fetchCoreFacts(queryClient: QueryClient, gameId: number): Promise<CoreFacts> {
  const [game, choices, others] = await Promise.all([
    queryClient.fetchQuery({ queryKey: queryKeys.game(gameId), queryFn: () => artworkCommands.getGameDetail(gameId) }),
    queryClient.fetchQuery({ queryKey: queryKeys.coreChoices, queryFn: coreChoiceCommands.getCoreChoices }),
    queryClient.fetchQuery({
      queryKey: queryKeys.otherCoreStates(gameId),
      queryFn: () => coreChoiceCommands.getOtherCoreStates(gameId),
    }),
  ]);
  const choice = choices.find(({ systemId }) => systemId === game?.platformId);
  return { canChoose: offersCores(choice), otherStates: others.length > 0 };
}

export function useOtherCoreStates(gameId: number) {
  return useQuery({
    queryKey: queryKeys.otherCoreStates(gameId),
    queryFn: () => coreChoiceCommands.getOtherCoreStates(gameId),
  });
}

/** Refetches what depends on the chosen cores: Settings, Detail, save states, resume info
 *  and the per-core config layer. */
export function refreshCoreChoiceViews(queryClient: QueryClient) {
  return Promise.all(
    [
      queryKeys.coreChoices,
      queryKeys.gameRoot,
      queryKeys.saveStatesRoot,
      queryKeys.resumeInfoRoot,
      queryKeys.gameplayConfigRoot,
    ].map((queryKey) => queryClient.invalidateQueries({ queryKey })),
  );
}

const CORE_CHOICE_WRITE = ["core-choice-write"];

interface CoreChoiceEdit {
  systemId: string;
  coreId: string;
}

/** Whether a new choice is still being stored, or the views that depend on it are old. */
export function useCoreChoicePending(): boolean {
  return useIsMutating({ mutationKey: CORE_CHOICE_WRITE }) > 0;
}

/** Stores a choice optimistically (rolled back + toast on error), then refetches what
 *  depends on it. */
export function useSetCoreChoice() {
  const queryClient = useQueryClient();
  const { showError } = useErrorToast();
  return useMutation({
    mutationKey: CORE_CHOICE_WRITE,
    scope: { id: "core-choice-write" },
    mutationFn: ({ systemId, coreId }: CoreChoiceEdit) => coreChoiceCommands.setCoreChoice(systemId, coreId),
    onMutate: async ({ systemId, coreId }) => {
      await queryClient.cancelQueries({ queryKey: queryKeys.coreChoices });
      const previous = queryClient.getQueryData<SystemCoreChoice[]>(queryKeys.coreChoices);
      queryClient.setQueryData<SystemCoreChoice[]>(queryKeys.coreChoices, (choices) =>
        choices?.map((choice) =>
          choice.systemId === systemId
            ? { ...choice, storedCoreId: coreId, effectiveCoreId: coreId, unavailable: null }
            : choice,
        ),
      );
      return { previous };
    },
    onError: (error, _edit, context) => {
      if (context?.previous) queryClient.setQueryData(queryKeys.coreChoices, context.previous);
      showError("Cannot change the core", errorMessage(error));
    },
    onSettled: () => refreshCoreChoiceViews(queryClient),
  });
}
