interface TickProps {
  readonly kind: "radio" | "checkbox";
  readonly on: boolean;
  readonly disabled?: boolean;
  readonly title: string;
  readonly about: string;
  readonly press: () => void;
}

export function Tick({ kind, on, disabled = false, title, about, press }: TickProps) {
  return (
    <button
      type="button"
      role={kind}
      aria-checked={on}
      class={`tick ${on ? "on" : ""}`}
      disabled={disabled}
      onClick={press}
    >
      <b>{title}</b>
      <small>{about}</small>
      {on && <i>{kind === "radio" ? "选中" : "用"}</i>}
    </button>
  );
}
