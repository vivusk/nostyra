// Settings → Gameplay → Touch controls (phones and tablets): opens the editor of a system's
// on-screen buttons. The same editor is in the menu of a running game.
import { useState } from "react";
import { errorMessage } from "../../api/tauri-commands";
import { systemCommands } from "../../api/tauri-commands-systems";
import { useSystems } from "../../hooks/use-system-queries";
import { useErrorToast } from "../error-toast";
import { SelectControl } from "../gameplay/gameplay-setting-controls";
import { SettingRow } from "./setting-row";
import { SettingsButton } from "./settings-button";

const CONTROL_ID = "touch-controls-system";

export function TouchControlsSection() {
  const { data: systems } = useSystems();
  const { showError } = useErrorToast();
  const [chosen, setChosen] = useState<string | null>(null);
  if (!systems?.length) return null;
  const systemId = chosen ?? systems[0].id;
  const edit = () =>
    systemCommands.editMobileControls(systemId).catch((error) => showError(errorMessage(error)));
  return (
    <div className="flex flex-col gap-3">
      <p className="m-0 text-xs leading-relaxed text-muted">
        Move the on-screen buttons, hide those you do not need, and move or resize the picture. Systems with the same
        buttons share your changes. Portrait and landscape each have their own. You can also do this in a game: Menu →
        Edit controls.
      </p>
      <SettingRow controlId={CONTROL_ID} label="System">
        <div className="flex min-w-0 flex-wrap items-center gap-3">
          <SelectControl
            controlId={CONTROL_ID}
            choices={systems.map(({ id, displayName }) => ({ value: id, label: displayName }))}
            value={systemId}
            onChange={setChosen}
          />
          <SettingsButton size="md" onClick={() => void edit()}>
            Edit
          </SettingsButton>
        </div>
      </SettingRow>
    </div>
  );
}
