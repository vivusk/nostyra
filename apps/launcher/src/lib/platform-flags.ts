/** Both native mobile editions use bundled cores and a system document picker. */
export function isMobile(setup?: { android?: boolean; ios?: boolean }): boolean {
  return setup?.android === true || setup?.ios === true;
}

/** What holds the player's saves, for sentences about the cloud's copy. */
export function deviceNoun(edition: string, setup?: Parameters<typeof isMobile>[0]): "this PC" | "this device" | "this browser" {
  if (edition === "web") return "this browser";
  return isMobile(setup) ? "this device" : "this PC";
}

// Tauri reports "desktop" on mobile too. Wait for setup before offering file deletion.
export function gameActions(edition: string, setup?: { android?: boolean; ios?: boolean }) {
  const desktop = edition === "desktop" && !!setup && !isMobile(setup);
  return { desktop, settings: desktop || edition === "web" };
}
