import { useArtworkAutoFetch, useArtworkCacheStats, useArtworkProgress, useClearArtworkCache, useSetArtworkAutoFetch, useStartArtworkFetch } from "../hooks/use-artwork-queries";
import { SettingsButton } from "./settings/settings-button";
import { SettingsToggle } from "./settings/settings-toggle";

function formatMegabytes(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** Settings → Artwork: auto-fetch toggle, fetch missing, cache size, clear cache. */
export function SettingsArtworkSection() {
  const { data: autoFetch = true } = useArtworkAutoFetch();
  const setAutoFetch = useSetArtworkAutoFetch();
  const { data: progress } = useArtworkProgress();
  const { data: stats } = useArtworkCacheStats();
  const startFetch = useStartArtworkFetch();
  const clearCache = useClearArtworkCache();
  const fetching = Boolean(progress);

  return (
    <>
      <SettingsToggle
        label="Download cover art automatically after a scan"
        checked={autoFetch}
        onChange={(v) => setAutoFetch.mutate(v)}
      />
      <p className="m-0 text-xs text-muted">
        {stats ? `${stats.files} images cached · ${formatMegabytes(stats.bytes)}` : "Cache size unknown"}
        {fetching && progress ? ` · fetching ${progress.done}/${progress.total}` : ""}
      </p>
      <div className="flex flex-wrap gap-3 phone:settings-action-pair">
        <SettingsButton onClick={() => startFetch.mutate(undefined)} disabled={fetching}>
          {fetching ? "Fetching artwork…" : "Fetch missing artwork"}
        </SettingsButton>
        <SettingsButton
          onClick={() => clearCache.mutate()}
          disabled={fetching || clearCache.isPending}
          title={fetching ? "Wait for the artwork fetch to finish" : undefined}
        >
          Clear artwork cache
        </SettingsButton>
      </div>
    </>
  );
}
