import type { ComponentChildren } from "preact";

interface FieldProps {
  readonly name: string;
  readonly flaw?: string | undefined;
  readonly hint?: string | undefined;
  readonly children: ComponentChildren;
}

export function Field({ name, flaw, hint, children }: FieldProps) {
  return (
    <div class={`field ${flaw === undefined ? "" : "wrong"}`} role="group" aria-label={name}>
      <span class="field-name">{name}</span>
      {children}
      {flaw !== undefined && <p class="problem">{flaw}</p>}
      {flaw === undefined && hint !== undefined && <p class="hint">{hint}</p>}
    </div>
  );
}

interface SegmentsProps<T extends string> {
  readonly label: string;
  readonly options: readonly { readonly id: T; readonly name: string }[];
  readonly chosen: T;
  readonly disabled?: boolean;
  readonly choose: (id: T) => void;
}

export function Segments<T extends string>(props: SegmentsProps<T>) {
  const { label, options, chosen, disabled = false, choose } = props;
  return (
    <div class="segments" role="radiogroup" aria-label={label}>
      {options.map(({ id, name }) => (
        <button
          key={id}
          type="button"
          role="radio"
          aria-checked={id === chosen}
          disabled={disabled}
          onClick={() => {
            choose(id);
          }}
        >
          {name}
        </button>
      ))}
    </div>
  );
}

interface NumberProps {
  readonly label: string;
  readonly value: number;
  readonly from: number;
  readonly to: number;
  readonly disabled?: boolean;
  readonly change: (value: number) => void;
}

export function Count({ label, value, from, to, disabled = false, change }: NumberProps) {
  const step = (by: number, name: string) => (
    <button
      type="button"
      aria-label={`${label}${name}`}
      disabled={disabled || value + by < from || value + by > to}
      onClick={() => {
        change(value + by);
      }}
    >
      {by > 0 ? "+" : "−"}
    </button>
  );
  return (
    <div class="count">
      {step(-1, "减一")}
      <output aria-label={label}>{value}</output>
      {step(1, "加一")}
    </div>
  );
}
