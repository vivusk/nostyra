// Texts and select options for the core chosen per system (Settings, Detail, the Play
// notice). Pure (type imports only) so `node --test` runs it directly. Core names may be
// a stored id this version does not know: they are only ever shown as plain text.
import type { CoreFallback, CoreOption, OtherCoreStates, SystemCoreChoice } from "../api/tauri-commands-core-choice";
import type { CoreFallbackNoticeEvent } from "../api/tauri-events";

export interface CoreSelectChoice {
  value: string;
  label: string;
  disabled: boolean;
}

const notAvailable = (name: string) => `${name} — not available`;

function optionLabel(option: CoreOption): string {
  // Without the note: the select cuts longer labels off.
  if (!option.available) return notAvailable(option.displayName);
  return option.isDefault ? `${option.displayName} (default)` : option.displayName;
}

/** The core the select shows: the stored one even when it cannot be used here. */
export function selectedCoreId(choice: SystemCoreChoice): string {
  return choice.unavailable?.id ?? choice.effectiveCoreId;
}

/** Select options of a system; a stored core outside its list is added, disabled. */
export function coreSelectChoices(choice: SystemCoreChoice): CoreSelectChoice[] {
  const choices = choice.options.map((option) => ({
    value: option.coreId,
    label: optionLabel(option),
    disabled: !option.available,
  }));
  const stored = choice.unavailable;
  if (stored && !choices.some(({ value }) => value === stored.id)) {
    choices.push({ value: stored.id, label: notAvailable(stored.displayName), disabled: true });
  }
  return choices;
}

/** The released core to turn to when a Nostyra core does not run a game. */
function fallbackCore(choice: SystemCoreChoice): CoreOption | undefined {
  return choice.options.find((option) => option.available && !option.experimental);
}

/** Notice beside the core picker while a core that is still being tested is selected. */
export function experimentalCoreText(choice: SystemCoreChoice): string | undefined {
  const used = choice.options.find(({ coreId }) => coreId === choice.effectiveCoreId);
  const other = fallbackCore(choice);
  if (!used?.experimental || !other) return undefined;
  return `${used.displayName} is still being tested. If the game does not run, choose ${other.displayName}.`;
}

/** Whether there is anything to choose on this device. */
export function offersCores(choice: SystemCoreChoice | undefined): boolean {
  return (choice?.options.filter((option) => option.available).length ?? 0) >= 2;
}

/** Line under a system whose chosen core cannot be used here. */
export function unavailableCoreText(choice: SystemCoreChoice): string | undefined {
  if (!choice.unavailable) return undefined;
  const used = choice.options.find(({ coreId }) => coreId === choice.effectiveCoreId)?.displayName;
  return `Chosen: ${choice.unavailable.displayName} — not available on this device. Using ${used ?? choice.effectiveCoreId}.`;
}

/** Notice on Play when the default core stands in for the chosen one. */
export function fallbackNoticeText({ wantedName, usedName, reason }: CoreFallbackNoticeEvent): string {
  const playing = `${wantedName} is not available on this device. Playing with ${usedName} instead.`;
  // A core of another system has no states of this one to come back to.
  if (reason === "not-for-system") return playing;
  return `${playing} ${wantedName} save states are kept and will be back when the core is available.`;
}

/** A core name as Detail shows it, without its "(libretro)" suffix. */
export function plainCoreName(coreName: string | null): string | null {
  return coreName?.replace(/ \(libretro\)$/, "") ?? null;
}

/** Detail: which core plays while the chosen one cannot (`coreName` as Detail shows it,
 *  with its "(libretro)" suffix). */
export function detailFallbackText(coreName: string | null, fallback: CoreFallback): string {
  const used = plainCoreName(coreName) ?? "the default core";
  return `Playing with ${used} — ${fallback.wantedName ?? fallback.wantedId} is not available on this device`;
}

/** Play dialog, beside the core picker: states another core has kept. */
export function keptStatesText({ coreName, count }: OtherCoreStates): string {
  const one = count === 1;
  return `${count} save ${one ? "state" : "states"} from ${coreName} ${one ? "is" : "are"} kept. Choose that core to use ${one ? "it" : "them"}.`;
}

/** Save states tab: states another core has kept, and how to get back to them. Settings
 *  cannot switch to a core that is not available here, so the text does not ask for it.
 *  `choice`: undefined = not known, null = this device has one core for the system. */
export function otherCoreStatesText(
  states: OtherCoreStates,
  systemLabel: string,
  choice: SystemCoreChoice | null | undefined,
): string {
  const one = states.count === 1;
  const kept = `${states.count} save ${one ? "state" : "states"} from ${states.coreName} ${one ? "is" : "are"} kept.`;
  const missing =
    choice === null || choice?.options.some((option) => option.displayName === states.coreName && !option.available);
  if (missing) return `${kept} ${one ? "It" : "They"} will be back when the core is available.`;
  return `${kept} Switch the ${systemLabel} core in Settings → Emulator cores to use ${one ? "it" : "them"}.`;
}
