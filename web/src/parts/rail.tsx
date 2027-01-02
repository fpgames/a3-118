import { reached, type Named } from "../model/steps.ts";

interface RailProps<T extends string> {
  readonly label: string;
  readonly steps: readonly Named<T>[];
  readonly now: T;
}

export function Rail<T extends string>({ label, steps, now }: RailProps<T>) {
  return (
    <ol class="rail" aria-label={label}>
      {steps.map(({ id, name }, index) => {
        const state = reached(steps, id, now);
        return (
          <li key={id} class={state} aria-current={state === "now" ? "step" : undefined}>
            <i>{state === "past" ? "✓" : index + 1}</i>
            <span>{name}</span>
          </li>
        );
      })}
    </ol>
  );
}
