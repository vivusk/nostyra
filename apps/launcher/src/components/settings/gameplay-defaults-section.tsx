import type { ReactNode } from "react";
import type { GameplayConfigKey } from "../../api/tauri-commands-gameplay";
import { useGameplayConfig, useSetGameplayConfigValue } from "../../hooks/use-gameplay-config-queries";
import { GameplayConfigForm } from "../gameplay/gameplay-config-form";

/** Settings → Gameplay defaults: the global layer (config/global.toml), used by every
 *  game that has no value of its own. Saves on change. */
export function GameplayDefaultsSection() {
  return (
    <GlobalLayerForm>
      Used by every game without its own setting (Game → Settings). Changes apply next time you play.
    </GlobalLayerForm>
  );
}

const GRAPHICS: GameplayConfigKey[] = ["video.graphics"];

/** Settings → Graphics on phones, which have none of the other defaults. */
export function GraphicsSection() {
  return <GlobalLayerForm only={GRAPHICS}>Changes apply next time you play.</GlobalLayerForm>;
}

function GlobalLayerForm({ only, children }: { only?: GameplayConfigKey[]; children: ReactNode }) {
  const { data: view, isError } = useGameplayConfig(null);
  const setValue = useSetGameplayConfigValue();

  if (!view) return isError ? <p className="m-0 text-sm text-text-soft">Gameplay settings could not be loaded.</p> : null;
  return (
    <>
      <p className="m-0 text-xs text-muted">{children}</p>
      <GameplayConfigForm
        layer={view.global}
        inherited={view.inherited}
        coreDefaults={view.core_defaults}
        only={only}
        presets={view.presets}
        onChange={(key, value) => setValue.mutate({ scope: "global", key, value })}
      />
    </>
  );
}
