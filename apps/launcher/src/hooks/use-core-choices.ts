// The core that plays each system: the choices (Settings → Emulator cores), storing one,
// and the save states other cores have kept for a game.
import { useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { queryKeys } from "../api/query-keys";
import { errorMessage } from "../api/tauri-commands";
import { coreChoiceCommands, type SystemCoreChoice } from "../api/tauri-commands-core-choice";
import { useErrorToast } from "../components/error-toast";

export function useCoreChoices() {
  return useQuery({ queryKey: queryKeys.coreChoices, queryFn: coreChoiceCommands.getCoreChoices });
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

interface CoreChoiceEdit {
  systemId: string;
  coreId: string;
}

/** Stores a choice optimistically (rolled back + toast on error), then refetches what
 *  depends on it. */
export function useSetCoreChoice() {
  const queryClient = useQueryClient();
  const { showError } = useErrorToast();
  return useMutation({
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
