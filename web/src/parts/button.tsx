import type { ComponentChildren } from "preact";
import { Shapes, useSize } from "./plate.tsx";
import { buttonPlate } from "./shape.ts";

interface BigProps {
  readonly tone?: "primary" | "secondary" | "danger";
  readonly disabled?: boolean;
  readonly onClick: () => void;
  readonly children: ComponentChildren;
}

const TONES = {
  primary: { fill: "var(--primary)", line: "var(--primary)" },
  secondary: { fill: "var(--secondary)", line: "var(--secondary-edge)" },
  danger: { fill: "var(--danger)", line: "var(--danger-edge)" },
};
const RESTING = { fill: "var(--glass-row)", line: "var(--glass-edge)" };

export function Big({ tone = "primary", disabled = false, onClick, children }: BigProps) {
  const [ref, size] = useSize<HTMLButtonElement>();
  const paint = disabled ? RESTING : TONES[tone];
  return (
    <button ref={ref} type="button" class={`big ${tone}`} disabled={disabled} onClick={onClick}>
      <Shapes size={size} paints={[{ shape: buttonPlate, ...paint, width: 1.6 }]} />
      <span class="plate-text">{children}</span>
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
