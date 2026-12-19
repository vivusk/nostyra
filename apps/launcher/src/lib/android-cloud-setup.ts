// Android has one pending owner, shared by Drive and SAF. Keep the lock even
// across Settings remounts until the backend finishes confirming or cancelling.
let busy = false;
const listeners = new Set<() => void>();

export const setupBusy = () => busy;
export function subscribeSetup(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function setBusy(value: boolean) {
  busy = value;
  listeners.forEach((notify) => notify());
}

export async function runAndroidSetup(
  start: () => Promise<unknown>,
  ask: () => Promise<boolean>,
  confirm: () => Promise<unknown>,
  cancel: () => Promise<void>,
) {
  if (busy) return;
  setBusy(true);
  try {
    await start();
  } catch (error) {
    // Ordinary mutation errors are displayed by the calling component.
    if (typeof error !== "object" || !error || !("kind" in error) ||
        error.kind !== "cloud_account_confirmation") return;
    if (await ask()) {
      try {
        await confirm();
        return;
      } catch {
        // A failed confirmation can leave the pending grant in place.
      }
    }
    await cancel();
  } finally {
    setBusy(false);
  }
}
