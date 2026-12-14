import { useState, type FormEvent } from "react";
import { errorMessage } from "../../api/tauri-commands";
import { useRaLogin } from "../../hooks/use-achievements-queries";
import { SettingsButton } from "./settings-button";

const INPUT =
  "h-10 min-w-0 flex-1 rounded-control border border-border-strong bg-surface-raised px-3 font-body text-sm text-text outline-none focus:border-accent phone:h-11 phone:flex-none";

/** Username + password → `ra_login`. The password lives only in this form's state and
 *  is cleared after every attempt; the backend stores the token, never the password. */
export function SettingsAchievementsLoginForm() {
  const login = useRaLogin();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!username.trim() || !password || login.isPending) return;
    login.mutate({ username: username.trim(), password }, { onSettled: () => setPassword("") });
  };

  return (
    <form onSubmit={submit} className="flex flex-col gap-3" aria-label="RetroAchievements login">
      <div className="flex flex-wrap gap-3 phone:flex-col phone:gap-2">
        <input
          type="text"
          autoComplete="username"
          placeholder="Username"
          aria-label="RetroAchievements username"
          value={username}
          onChange={(e) => setUsername(e.target.value)}
          className={INPUT}
        />
        <input
          type="password"
          autoComplete="current-password"
          placeholder="Password"
          aria-label="RetroAchievements password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          className={INPUT}
        />
        <SettingsButton
          type="submit"
          variant="primary"
          size="md"
          padX="px-5"
          disabled={!username.trim() || !password || login.isPending}
        >
          {login.isPending ? "Logging in…" : "Log in"}
        </SettingsButton>
      </div>
      {login.isError && (
        <p role="alert" className="m-0 text-sm text-danger">
          {errorMessage(login.error)}
        </p>
      )}
      <p className="m-0 text-xs text-muted">
        No account? Create one for free at retroachievements.org.
      </p>
    </form>
  );
}
