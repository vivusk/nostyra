// Android's Back button and gesture. Without a listener Tauri leaves the app from every page,
// since the launcher has no browser history.
import { useEffect, useRef } from "react";
import { systemCommands } from "../api/tauri-commands-systems";
import { onBackButton } from "../backend";
import { nextBackStep } from "./back-step";
import { useNavigation } from "./navigation-context";

/** What Escape does: the dialog may refuse. */
function cancelDialog(dialog: HTMLDialogElement) {
  if (dialog.dispatchEvent(new Event("cancel", { cancelable: true }))) dialog.close();
}

export function useAndroidBack(android: boolean) {
  const navigation = useNavigation();
  const latest = useRef(navigation);
  latest.current = navigation;

  useEffect(() => {
    if (!android) return;
    const listening = onBackButton(() => {
      const { route, canGoBack, back, navigate } = latest.current;
      const menu = document.querySelector('[role="menu"]');
      const dialogs = document.querySelectorAll<HTMLDialogElement>("dialog[open]");
      const dialog = document.activeElement?.closest<HTMLDialogElement>("dialog[open]") ?? dialogs[dialogs.length - 1];
      const step = nextBackStep({ menuOpen: !!menu, dialogOpen: !!dialog, canGoBack, atHome: route.page === "home" });
      if (step === "menu") menu?.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      else if (step === "dialog") cancelDialog(dialog);
      else if (step === "previous") back();
      else if (step === "home") navigate({ page: "home" });
      else void systemCommands.leaveAndroidApp();
    });
    return () => void listening.then((stop) => stop());
  }, [android]);
}
