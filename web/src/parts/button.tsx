import type { ComponentChildren } from "preact";

interface BigProps {
  readonly tone?: "primary" | "secondary" | "danger";
  readonly disabled?: boolean;
  readonly onClick: () => void;
  readonly children: ComponentChildren;
}

export function Big({ tone = "primary", disabled = false, onClick, children }: BigProps) {
  return (
    <button type="button" class={`big ${tone}`} disabled={disabled} onClick={onClick}>
      {children}
    </button>
  );
}

interface SmallProps {
  readonly danger?: boolean;
  readonly disabled?: boolean;
  readonly onClick: () => void;
  readonly children: ComponentChildren;
}

export function Small({ danger = false, disabled = false, onClick, children }: SmallProps) {
  return (
    <button type="button" class={`small ${danger ? "danger" : ""}`} disabled={disabled} onClick={onClick}>
      {children}
    </button>
  );
}
