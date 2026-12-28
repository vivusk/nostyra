// A game's effective config on the web: the same four TOML layers the desktop
// runner reads (global, system, core — only when the web core is the desktop's
// libretro core or our own, plan Q9 — and the game layer), merged by the shared Rust rules
// through wasm (`config_resolve`). Values are keyed by dotted name ("resume.mode").
import type { CoreOption, WebSystem } from "../catalog/web-systems";
import { readScopeLayers, writeScopeLayer } from "../config/config-scope";
import type { DataDir } from "../fs/data-dir";
import { loadWasm } from "../wasm/wasm-module";
import { gameConfigPath, type GameKey } from "./game-data-paths";

export type ConfigValues = Record<string, unknown>;

/** Resolved known values for `game` (built-in defaults where no layer sets a key). */
export async function resolveGameConfig(data: DataDir, system: WebSystem, coreLayerId: string | null, game: GameKey): Promise<ConfigValues> {
  const gamePath = await gameConfigPath(data, game);
  const [global, systemLayer, core, gameLayer] = await Promise.all([
    data.readText("config/global.toml"),
    data.readText(`config/system/${system.id}.toml`),
    coreLayerId ? data.readText(`config/core/${coreLayerId}.toml`) : Promise.resolve(null),
    gamePath ? data.readText(gamePath) : Promise.resolve(null),
  ]);
  const wasm = await loadWasm();
  const view = JSON.parse(wasm.config_resolve(system.id, global, systemLayer, core, gameLayer)) as {
    values: ConfigValues;
    warnings: string[];
  };
  for (const warning of view.warnings) console.warn(warning);
  return view.values;
}

const coreOptionKey = (key: string) => `core_options.${key}`;

/** The chosen values of `options`, as far as they are ones that the core has. */
export function coreOptionsOf(values: ConfigValues, options: readonly CoreOption[]): Record<string, string> {
  const chosen = options.map(({ key, values: known }) => [key, known.find(([value]) => value === values[coreOptionKey(key)])?.[0]]);
  return Object.fromEntries(chosen.filter(([, value]) => value !== undefined));
}

/** Keeps an option for this game, where the desktop's "Save for this game" does. */
export async function keepCoreOption(gameId: number, key: string, value: string): Promise<void> {
  const layers = await readScopeLayers({ gameId });
  const wasm = await loadWasm();
  const edits = JSON.stringify([{ key: coreOptionKey(key), value }]);
  await writeScopeLayer(layers, wasm.config_set_values(layers.texts[layers.editIndex], edits));
}

/** What Play does with a resume point, and whether exits write one. */
export interface ResumeSettings {
  mode: "ask" | "always" | "never";
  autoSave: boolean;
}

export function resumeSettings(values: ConfigValues): ResumeSettings {
  const mode = values["resume.mode"];
  return {
    mode: mode === "always" || mode === "never" ? mode : "ask",
    autoSave: values["resume.auto_save"] !== false,
  };
}
