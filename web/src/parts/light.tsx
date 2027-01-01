import type { Light as Check } from "../model/order.ts";

type Kind = Check | "waiting";

const SHAPES: Record<Kind, { readonly solid: boolean; readonly path: string }> = {
  failed: { solid: true, path: "M5.4 5.4l5.2 5.2M10.6 5.4l-5.2 5.2" },
  running: { solid: false, path: "M8 1.8a6.2 6.2 0 1 1-6.2 6.2" },
  passed: { solid: true, path: "M4.6 8.3l2.4 2.4 4.5-5" },
  skipped: { solid: false, path: "M14.2 8a6.2 6.2 0 1 1-12.4 0 6.2 6.2 0 1 1 12.4 0M5.2 8h5.6" },
  waiting: { solid: false, path: "M14.2 8a6.2 6.2 0 1 1-12.4 0 6.2 6.2 0 1 1 12.4 0M8 4.6v3.6l2.3 1.5" },
  unknown: {
    solid: false,
    path: "M14.2 8a6.2 6.2 0 1 1-12.4 0 6.2 6.2 0 1 1 12.4 0M6.2 6.5a1.8 1.8 0 1 1 2.6 1.6c-.6.3-.8.6-.8 1.2M8 11.4v.1",
  },
};

interface LightProps {
  readonly kind: Kind;
  readonly label?: string;
}

export function Light({ kind, label }: LightProps) {
  const { solid, path } = SHAPES[kind];
  const named = label === undefined ? { "aria-hidden": true } : { role: "img" as const, "aria-label": label };
  return (
    <svg class={`light ${kind}`} viewBox="0 0 16 16" {...named}>
      {label !== undefined && <title>{label}</title>}
      {solid && <circle cx="8" cy="8" r="7" />}
      <path class={solid ? "cut" : ""} d={path} />
    </svg>
  );
}
