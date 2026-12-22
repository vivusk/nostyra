import { useMutation } from "@tanstack/react-query";
import { commands, errorMessage } from "../../api/tauri-commands";

/** Settings → About: opens nostyra.com/privacy/ in the system browser. */
export function SettingsPrivacyPolicyLink() {
  const openPolicy = useMutation({ mutationFn: commands.openPrivacyPolicy });
  return (
    <div className="flex flex-col items-start gap-1">
      <button
        type="button"
        onClick={() => openPolicy.mutate()}
        className="cursor-pointer border-0 bg-transparent p-0 py-2 font-body text-sm text-link underline"
      >
        Privacy policy
      </button>
      {openPolicy.error && <p role="alert" className="m-0 text-sm text-warning">{errorMessage(openPolicy.error)}</p>}
    </div>
  );
}
