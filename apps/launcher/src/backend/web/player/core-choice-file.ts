// The user's core choice per system: `config/core-choices/<system>.json`, the file the
// desktop reads and writes (crates/config-layers core_choice_store.rs), so a shared Data
// folder has one choice. Pure (node --test).

const VALID_ID = /^[a-z0-9_-]{1,64}$/;
/** Far above any real file. */
const MAX_LENGTH = 4096;

export function coreChoicePath(systemId: string): string {
  return `config/core-choices/${systemId}.json`;
}

/** The stored core id; null when nothing was chosen or the file is damaged. */
export function parseCoreChoice(text: string | null): string | null {
  if (text === null || text.length > MAX_LENGTH) return null;
  try {
    const core = (JSON.parse(text) as { core?: unknown } | null)?.core;
    return typeof core === "string" && VALID_ID.test(core) ? core : null;
  } catch {
    return null;
  }
}

export function coreChoiceText(coreId: string): string {
  return JSON.stringify({ core: coreId });
}
