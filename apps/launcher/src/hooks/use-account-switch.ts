import { useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { cloudCommands } from "../api/tauri-commands-cloud";
import { errorMessage } from "../api/tauri-commands";
import { useErrorToast } from "../components/error-toast";
import { runAndroidSetup, setupBusy, subscribeSetup } from "../lib/android-cloud-setup";
import { useCloudConfirmAndroidAccount } from "./use-cloud-queries";

export const useSetupBusy = () => useSyncExternalStore(subscribeSetup, setupBusy);

/** A request owns its dialog until dismissal or navigation away. */
export function useAccountSwitch(reset: () => void) {
  const confirm = useCloudConfirmAndroidAccount();
  const { showError } = useErrorToast();
  const pending = useSetupBusy();
  const mounted = useRef(false);
  const [answer, setAnswer] = useState<(yes: boolean) => void>();
  const dismiss = useRef<(() => void) | null>(null);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      dismiss.current?.();
    };
  }, []);

  function ask() {
    if (!mounted.current) return Promise.resolve(false);
    return new Promise<boolean>((resolve) => {
      dismiss.current = () => resolve(false);
      setAnswer(() => resolve);
    }).finally(() => {
      dismiss.current = null;
      if (mounted.current) {
        setAnswer(undefined);
        reset();
      }
    });
  }

  return {
    pending,
    run: (start: () => Promise<unknown>) => {
      void runAndroidSetup(start, ask, () => confirm.mutateAsync(), cloudCommands.cancelSignIn)
        .catch((error) => showError("Cannot cancel account switch", errorMessage(error)));
    },
    // ConfirmDialog also calls onClose after onConfirm. Only the first answer wins.
    dialog: answer ? { onConfirm: () => answer(true), onClose: () => answer(false) } : null,
  };
}
