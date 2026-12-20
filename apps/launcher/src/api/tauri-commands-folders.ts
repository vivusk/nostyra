import { invoke } from "../backend";

/** Keep Files labels separate from the stable opaque URI used by the scanner. */
export async function pickMobileRomTree(): Promise<string | null> {
  const pick = await invoke<{ uri: string; label?: string } | null>("pick_mobile_rom_tree");
  if (pick?.label && pick.uri.startsWith("nostyra-folder://")) {
    try {
      localStorage.setItem(pick.uri, pick.label);
    } catch {
      // The folder is usable even when WebKit storage is full.
    }
  }
  return pick?.uri ?? null;
}
