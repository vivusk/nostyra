// One-line status shown on a collapsed Settings row (Cores, BIOS). Pure: no imports.

export interface StatusSummary {
  label: string;
  /** Shown with ⚠; a BIOS row with a warning opens by default. */
  warning: boolean;
}

export interface CoreSummaryInput {
  installed: boolean;
  version: string | null;
  downloadPercent: number | null;
  downloading: boolean;
}

/** "Downloading… 42%", "Installed · 1.2.3", "Installed (manual)" or "Not installed".
 *  A core that is not installed is not a warning: it is offered on the first Play. */
export function coreStatusSummary(input: CoreSummaryInput): StatusSummary {
  if (input.downloading) {
    const label = input.downloadPercent === null ? "Downloading…" : `Downloading… ${input.downloadPercent}%`;
    return { label, warning: false };
  }
  if (input.installed) {
    return { label: input.version === null ? "Installed (manual)" : `Installed · ${input.version}`, warning: false };
  }
  return { label: "Not installed", warning: false };
}

export interface BiosSummaryInput {
  hleFallback: boolean;
  regions: { fileName: string | null }[];
  files: { valid: boolean; warning: string | null }[];
}

/** "Real BIOS" / "HLE" / "BIOS missing", suffixed " · invalid file" or " · warning".
 *  HLE without any file is not a warning. */
export function biosStatusSummary(core: BiosSummaryInput): StatusSummary {
  const anyReal = core.regions.some((r) => r.fileName !== null);
  const invalid = core.files.some((f) => !f.valid);
  const fileWarning = core.files.some((f) => f.valid && f.warning !== null);
  const missing = !anyReal && !core.hleFallback;
  const base = missing ? "BIOS missing" : anyReal ? "Real BIOS" : "HLE";
  const label = invalid ? `${base} · invalid file` : fileWarning ? `${base} · warning` : base;
  return { label, warning: missing || invalid || fileWarning };
}
