import { isMobile } from "../../lib/platform-flags";
import type { RaAccount } from "../../api/tauri-commands-achievements";
import type { GameplayConfigKey } from "../../api/tauri-commands-gameplay";
import { useAchievementsCapabilities, useRaAccount, useRaLogout } from "../../hooks/use-achievements-queries";
import { useGameplayConfig, useSetGameplayConfigValue } from "../../hooks/use-gameplay-config-queries";
import { useSetupState } from "../../hooks/use-library-queries";
import { SettingsAchievementsLoginForm } from "./settings-achievements-login-form";
import { SettingsButton } from "./settings-button";
import { SettingsHelp } from "./settings-help";
import { SettingsToggle } from "./settings-toggle";

type ToggleKey = Extract<GameplayConfigKey, `achievements.${string}`>;

interface Toggle {
  key: ToggleKey;
  label: string;
  help?: string;
  desktopOnly?: boolean;
}

const TOGGLES: Toggle[] = [
  { key: "achievements.enabled", label: "Enable achievements", help: "Off: games start without RetroAchievements" },
  { key: "achievements.sound", label: "Unlock sound", desktopOnly: true },
  { key: "achievements.leaderboard_popups", label: "Leaderboard pop-ups", help: "Start, fail and submit messages in game", desktopOnly: true },
  {
    key: "achievements.patched_rom_fallback",
    label: "Use original ROM achievements for patched games (softcore)",
    help: "Achievements may misfire if the patch changes game memory.",
  },
];

const HARDCORE: Toggle = {
  key: "achievements.hardcore",
  label: "Hardcore",
  help: "Hardcore: no save-state loading, rewind or resume; requires restart of the game",
};

/** Settings → RetroAchievements: account, credential storage notice and gameplay toggles. */
export function SettingsAchievementsSection() {
  const { data: setup } = useSetupState();
  const { data: account, isPending } = useRaAccount();
  const { data: capabilities } = useAchievementsCapabilities();
  const { data: view } = useGameplayConfig(null);
  const setValue = useSetGameplayConfigValue();
  const mobile = isMobile(setup);
  const toggles = TOGGLES.filter((toggle) => !mobile || !toggle.desktopOnly);
  if (!mobile && capabilities?.hardcoreUi) toggles.push(HARDCORE);

  return (
    <>
      {isPending ? null : account ? <AccountLine account={account} /> : <SettingsAchievementsLoginForm />}
      <SettingsHelp
        more={mobile ? undefined : (
          <>
            The token is in &lt;data folder&gt;/achievements/credentials.json — anyone with access to this PC
            account can read it; Log out deletes it.
          </>
        )}
      >
        {mobile
          ? "Your password is used once and never stored. Your login token is encrypted on this device."
          : "Your password is used once and never stored; your login token is saved unencrypted on this PC."}
      </SettingsHelp>
      {view && (
        <div className="flex flex-col gap-2">
          {toggles.map(({ key, label, help }) => (
            <SettingsToggle
              key={key}
              label={label}
              help={help}
              checked={Boolean(view.resolved[key])}
              onChange={(v) => setValue.mutate({ scope: "global", key, value: v })}
            />
          ))}
        </div>
      )}
      <p className="m-0 text-xs text-muted">Changes apply next time you start a game.</p>
    </>
  );
}

function AccountLine({ account }: { account: RaAccount }) {
  const logout = useRaLogout();
  // Known only right after a login in this launcher run (the file keeps no points).
  const points =
    account.points !== null ? ` (${account.points} points · ${account.softcorePoints ?? 0} softcore)` : "";
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-control bg-surface-raised px-4 py-2 text-sm phone:settings-inline-action">
      <span className="flex-1 phone:wrap-anywhere">
        Logged in as <strong>{account.user}</strong>
        {points}
      </span>
      <SettingsButton size="sm" onClick={() => logout.mutate()} disabled={logout.isPending}>
        Log out
      </SettingsButton>
    </div>
  );
}
