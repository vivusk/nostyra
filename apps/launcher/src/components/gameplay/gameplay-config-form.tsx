import { useId } from "react";
import { capabilities, edition } from "../../backend";
import { useSetupState } from "../../hooks/use-library-queries";
import { isMobile } from "../../lib/platform-flags";
import type { CoreDefault, GameplayConfig, GameplayConfigKey } from "../../api/tauri-commands-gameplay";
import { baseChoices, coreDefaultsLabel, graphicsHelp, valueLabel, type Choice } from "./gameplay-config-choices";
import { SegmentedControl, SelectControl } from "./gameplay-setting-controls";
import { SettingRow } from "../settings/setting-row";

type GameplayValue = GameplayConfig[GameplayConfigKey];

interface GameplayConfigFormProps {
  /** Values set in the layer being edited (global.toml or this game's file). */
  layer: Partial<GameplayConfig>;
  /** What applies where `layer` has no value. */
  inherited: GameplayConfig;
  /** Game scope: every row offers "Use default (…)". */
  forGame?: boolean;
  /** Global scope: cores that start with another value, named in a "Default (…)" choice. */
  coreDefaults?: CoreDefault[];
  /** Only these rows (default: every one that this edition has). */
  only?: GameplayConfigKey[];
  /** Bundled shader presets besides "none". */
  presets: string[];
  /** `null` = "Use default" (clears the key from the layer). */
  onChange: (key: GameplayConfigKey, value: GameplayValue | null) => void;
}

/** Only the desktop runner also saves during play. The systems with 3 minutes are
 *  `system_catalog::LARGE_STATE_SYSTEMS`. */
const RESUME_POINT_HELP =
  edition === "web"
    ? "When you exit a game, for Continue"
    : "On exit and every minute of play (3 min on PSP, Dreamcast, PlayStation 2, GameCube, Wii), for Continue";

const ALL_ROWS: { key: GameplayConfigKey; label: string; help?: string; control: "select" | "segmented" | "toggle" }[] = [
  { key: "video.start_fullscreen", label: "Start games in fullscreen", help: "Use the fullscreen shortcut (F11 by default) to switch modes while playing", control: "toggle" },
  { key: "video.shader", label: "Shader", control: "select" },
  { key: "video.scaling", label: "Scaling", control: "segmented" },
  { key: "video.graphics", label: "Graphics", control: "segmented" },
  { key: "latency.run_ahead_frames", label: "Run-ahead", help: "Reduces input lag; uses more CPU", control: "segmented" },
  { key: "rewind.enabled", label: "Rewind", help: "Hold the Rewind shortcut in game (Backspace or LT / L2 by default)", control: "toggle" },
  { key: "rewind.buffer_mb", label: "Rewind memory", control: "select" },
  { key: "resume.mode", label: "Resume", help: "On Play: ask to continue, always continue, or always start fresh", control: "segmented" },
  { key: "resume.auto_save", label: "Save resume point", help: RESUME_POINT_HELP, control: "toggle" },
];

/** Rows supported by this edition's player. */
const ROWS = ALL_ROWS.filter(
  ({ key }) =>
    (key !== "video.start_fullscreen" || capabilities.startFullscreen) &&
    (key !== "video.shader" || capabilities.shaders) &&
    (key !== "video.scaling" || capabilities.videoScaling) &&
    (key !== "latency.run_ahead_frames" || capabilities.runAhead) &&
    (!key.startsWith("rewind.") || capabilities.rewind),
);

/** The gameplay settings (video, latency, rewind, resume) for one config layer, shared by Settings → Gameplay
 *  defaults (global) and Detail → Settings (game, with "Use default" choices and
 *  "Overridden" badges). Each change is written at once by the caller. */
export function GameplayConfigForm({ layer, inherited, forGame = false, coreDefaults = [], only, presets, onChange }: GameplayConfigFormProps) {
  const idPrefix = useId();
  const sharper = edition === "desktop" && !isMobile(useSetupState().data);
  const rows = only ? ROWS.filter(({ key }) => only.includes(key)) : ROWS;
  return (
    <div className="flex flex-col">
      {rows.map(({ key, label, help, control }) => {
        const controlId = `${idPrefix}-${key.replace(".", "-")}`;
        const own = layer[key];
        const defaultLabel = forGame
          ? `Use default (${valueLabel(key, inherited[key], presets)})`
          : coreDefaultsLabel(key, inherited[key], coreDefaults, presets);
        // With such a choice (null), it is the one shown while the layer leaves the key unset.
        const current: GameplayValue | null = own ?? (defaultLabel ? null : inherited[key]);
        const change = (value: GameplayValue | null) => {
          if (value !== current) onChange(key, value);
        };
        const choices = buildChoices(key, current, defaultLabel, presets, sharper);
        return (
          <SettingRow key={key} controlId={controlId} label={label} help={key === "video.graphics" ? graphicsHelp(sharper) : help} overridden={forGame && own !== undefined}>
            {control === "select" ? (
              <SelectControl controlId={controlId} choices={choices} value={current} onChange={change} />
            ) : control === "toggle" && !forGame ? (
              <input
                id={controlId}
                type="checkbox"
                checked={Boolean(current)}
                onChange={(e) => change(e.target.checked)}
                className="h-5 w-5 cursor-pointer accent-[var(--color-accent)]"
              />
            ) : (
              <SegmentedControl controlId={controlId} choices={choices} value={current} onChange={change} />
            )}
          </SettingRow>
        );
      })}
    </div>
  );
}

/** The default choice first (if there is one), the fixed values, then a value set in the file
 *  outside that list (custom shader path, odd rewind size) as a read-only extra. */
function buildChoices(
  key: GameplayConfigKey,
  current: GameplayValue | null,
  defaultLabel: string | null,
  presets: string[],
  sharper: boolean,
): Choice<GameplayValue>[] {
  const values: GameplayValue[] = baseChoices(key, presets).filter((value) => value !== "high" || sharper);
  if (current !== null && !values.includes(current)) values.push(current);
  const choices: Choice<GameplayValue>[] = values.map((value) => ({ value, label: valueLabel(key, value, presets) }));
  if (defaultLabel) choices.unshift({ value: null, label: defaultLabel });
  return choices;
}
