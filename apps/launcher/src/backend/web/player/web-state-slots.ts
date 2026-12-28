// Save states in the game's save folder. Our own cores share the desktop's files
// (`nostyra-slot0..9` / `nostyra-auto`): the same core runs on both sides. EmulatorJS's
// cores have their own: `web-slot0..9` / `web-auto` with
// `.state` (EmulatorJS's RetroArch-wrapped bytes, opaque; ours are packed), `.json` (the desktop's
// sidecar format, `build: "web"`) and `.png`. Never the desktop's `slotN` / `auto`
// names (plan, user note): each app lists only its own. Names, sidecars and the
// refusal rule come from the shared Rust code through wasm.
import type { SaveStateSlot, StateSlotId } from "../../../api/tauri-commands-gameplay";
import type { DataDir } from "../fs/data-dir";
import { loadWasm } from "../wasm/wasm-module";
import { dataDirRef } from "./data-dir-refs";
import type { PlayCore } from "./play-core";
import { stateFilePaths, stemArgument } from "./web-file-names";

/** Slots in listing order: the resume point first, then 0–9. */
export const WEB_SLOTS: readonly StateSlotId[] = ["auto", 0, 1, 2, 3, 4, 5, 6, 7, 8, 9];

export interface StateSidecarJson {
  core_name: string;
  core_version: string;
  created_at: number;
  sram_crc32?: number;
  save_file_crc32?: number;
  card_files_crc32?: Record<string, number>;
  rom_patch_crc32?: number;
}

/** `{dir}/web-slot3.state` etc.; throws for a slot outside 0–9 / auto. */
export async function webStateFiles(dir: string, slot: StateSlotId, core: PlayCore) {
  const wasm = await loadWasm();
  const argument = stemArgument(slot);
  const stem = core.kind === "own" ? wasm.own_state_stem(argument) : wasm.web_state_stem(argument);
  if (!stem) throw new Error(`Save slot ${String(slot)} does not exist (0–9 or auto).`);
  return stateFilePaths(dir, stem);
}

function parseSidecar(text: string | null): StateSidecarJson | null {
  try {
    return text ? (JSON.parse(text) as StateSidecarJson) : null;
  } catch {
    return null;
  }
}

/** Why `core` cannot load the state with this sidecar. */
async function refusalOf(sidecar: string | null, core: PlayCore): Promise<string | null> {
  if (!sidecar) return null;
  const wasm = await loadWasm();
  return (core.kind === "own" ? wasm.own_state_refusal(sidecar, core.id) : wasm.web_state_refusal(sidecar, core.id)) ?? null;
}

/** One slot as `list_save_states` shows it, or null when it holds no state. */
async function readSlot(data: DataDir, dir: string, slot: StateSlotId, core: PlayCore): Promise<SaveStateSlot | null> {
  const files = await webStateFiles(dir, slot, core);
  const state = await data.readFile(files.state);
  if (!state) return null;
  const text = await data.readText(files.sidecar);
  const sidecar = parseSidecar(text);
  const thumbnail = await data.readFile(files.thumbnail);
  return {
    slot,
    coreId: core.id,
    createdAt: sidecar?.created_at ?? Math.floor(state.lastModified / 1000),
    coreName: sidecar?.core_name ?? null,
    coreVersion: sidecar?.core_version ?? null,
    thumbnailPath: thumbnail ? dataDirRef(files.thumbnail) : null,
    sizeBytes: state.size,
    incompatibleReason: await refusalOf(text, core),
  };
}

/** Used web slots, resume point first. */
export async function listWebStates(data: DataDir, dir: string, core: PlayCore): Promise<SaveStateSlot[]> {
  const slots = await Promise.all(WEB_SLOTS.map((slot) => readSlot(data, dir, slot, core)));
  return slots.filter((slot): slot is SaveStateSlot => slot !== null);
}

/** The slot's sidecar (null when missing or unreadable). */
export async function readWebStateSidecar(data: DataDir, dir: string, slot: StateSlotId, core: PlayCore): Promise<StateSidecarJson | null> {
  return parseSidecar(await data.readText((await webStateFiles(dir, slot, core)).sidecar));
}

/** A state to load: its bytes, or why it cannot be loaded (empty / refused). */
export async function readWebState(
  data: DataDir,
  dir: string,
  slot: StateSlotId,
  core: PlayCore,
): Promise<{ bytes: Uint8Array } | { refusal: string }> {
  const files = await webStateFiles(dir, slot, core);
  const state = await data.readFile(files.state);
  const label = slot === "auto" ? "The resume point" : `Slot ${slot}`;
  if (!state) return { refusal: `${label} is empty.` };
  const why = await refusalOf(await data.readText(files.sidecar), core);
  if (why) return { refusal: `${label} cannot be loaded: ${why.charAt(0).toLowerCase()}${why.slice(1)}.` };
  const file = new Uint8Array(await state.arrayBuffer());
  const bytes = core.kind === "own" ? (await loadWasm()).own_state_of_file(file, core.id) : file;
  return bytes ? { bytes } : { refusal: `${label} is damaged.` };
}

export interface NewWebState {
  core: PlayCore;
  /** Version of our own core as it says itself. */
  coreVersion: string;
  state: Uint8Array;
  screenshot: Uint8Array | null;
  sramCrc32: number | null;
  saveFileCrc32: number | null;
  cardFilesCrc32: Record<string, number>;
  patchCrc32: number | null;
}

async function newSidecar({ core, coreVersion, state, sramCrc32, saveFileCrc32, cardFilesCrc32, patchCrc32 }: NewWebState): Promise<string> {
  const wasm = await loadWasm();
  const createdAt = Math.floor(Date.now() / 1000);
  if (core.kind === "ejs") return wasm.web_state_sidecar(core.id, createdAt, sramCrc32, patchCrc32, state);
  const facts = { coreName: core.id, coreVersion, createdAt, sramCrc32, saveFileCrc32, cardFilesCrc32, romPatchCrc32: patchCrc32 };
  return wasm.own_state_sidecar(JSON.stringify(facts), state);
}

/** Writes the slot (state, thumbnail, then sidecar); an old thumbnail goes when
 *  there is no new one. The old sidecar goes first of all: without one there is no
 *  Continue, with the old one there would be one that warns by the wrong save. */
export async function writeWebState(data: DataDir, dir: string, slot: StateSlotId, value: NewWebState): Promise<void> {
  const files = await webStateFiles(dir, slot, value.core);
  const sidecar = await newSidecar(value);
  const state = value.core.kind === "own" ? (await loadWasm()).own_state_file(value.state) : value.state;
  await data.writeFile(files.state, state);
  await data.remove(files.sidecar);
  if (value.screenshot) await data.writeFile(files.thumbnail, value.screenshot);
  else await data.remove(files.thumbnail);
  await data.writeFile(files.sidecar, sidecar);
}

/** Removes the slot's files (state first: the slot stops listing at once). */
export async function deleteWebState(data: DataDir, dir: string, slot: StateSlotId, core: PlayCore): Promise<void> {
  const files = await webStateFiles(dir, slot, core);
  for (const path of [files.state, files.sidecar, files.thumbnail]) await data.remove(path);
}
