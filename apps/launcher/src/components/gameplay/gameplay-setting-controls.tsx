// Building blocks of the gameplay settings form: a select and a segmented button
// group (the labelled row is `settings/setting-row`). Choices are matched by value;
// `null` = "Use default".
import type { Choice } from "./gameplay-config-choices";

interface ChoiceControlProps<V> {
  controlId: string;
  choices: Choice<V>[];
  value: V | null;
  onChange: (value: V | null) => void;
}

/** Native select (keyboard + pad friendly); options are indexed so any value type works. */
export function SelectControl<V>({ controlId, choices, value, onChange }: ChoiceControlProps<V>) {
  const selected = choices.findIndex((choice) => choice.value === value);
  return (
    <select
      id={controlId}
      value={selected}
      onChange={(e) => onChange(choices[Number(e.target.value)].value)}
      className="h-10 max-w-80 cursor-pointer truncate rounded-control border border-border-strong bg-surface-raised px-3 font-body text-sm font-semibold text-text outline-none focus:border-accent"
    >
      {choices.map((choice, index) => (
        <option key={choice.label} value={index} disabled={choice.disabled} className="bg-surface-raised">
          {choice.label}
        </option>
      ))}
    </select>
  );
}

/** Pill buttons (Library filter style); the active one has `aria-pressed`. */
export function SegmentedControl<V>({ controlId, choices, value, onChange }: ChoiceControlProps<V>) {
  return (
    <div id={controlId} role="group" aria-labelledby={`${controlId}-label`} className="flex flex-wrap gap-2">
      {choices.map((choice) => {
        const active = choice.value === value;
        return (
          <button
            key={choice.label}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(choice.value)}
            className={`h-9 cursor-pointer rounded-[18px] border px-3.5 font-body text-sm font-medium ${
              active
                ? "border-text bg-text text-app-bg"
                : "border-border-strong bg-transparent text-text-soft hover:border-[#4A4A55] hover:text-white"
            }`}
          >
            {choice.label}
          </button>
        );
      })}
    </div>
  );
}
