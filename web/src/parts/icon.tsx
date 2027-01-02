import type { ComponentChildren } from "preact";

const PATHS = {
  monitor: "M1.800 2.800h12.400v8.200H1.800zM5 13.700h6M8 11v2.700",
  flow: "M1.800 4h3.400v3.400H1.800zM10.800 4h3.400v3.400h-3.400zM5.200 5.700h5.600M8 5.700v5.600h2.800M10.800 9.600h3.400V13h-3.400z",
  crown: "M2 12.800h12M2.400 10.600 1.800 4.400l3.400 2.400L8 2.800l2.800 4 3.400-2.400-.600 6.200z",
  person:
    "M8 7.600a2.700 2.700 0 1 0 0-5.400 2.700 2.700 0 0 0 0 5.400M2.600 13.800c.400-2.900 2.500-4.300 5.400-4.300s5 1.400 5.400 4.300",
  refresh: "M13.600 8a5.600 5.600 0 1 1-1.700-4M12.200 1.600V4.400H9.400",
  plus: "M8 2.600v10.800M2.600 8h10.800",
  cross: "M3.600 3.600l8.800 8.800M12.400 3.600l-8.800 8.800",
  check: "M2.800 8.600l3.400 3.400 7-8",
  pause: "M5.400 3v10M10.600 3v10",
  play: "M4.600 2.800 12.800 8l-8.200 5.200z",
  sliders: "M2 4.600h5.400M10.600 4.600H14M9 3v3.200M2 11.400h2.400M7.600 11.400H14M6 9.800V13",
  eye: "M1.500 8S4 3.500 8 3.500 14.500 8 14.500 8 12 12.500 8 12.500 1.500 8 1.500 8M10 8a2 2 0 1 1-4 0 2 2 0 1 1 4 0",
  leave: "M6.400 2.400H2.600v11.200h3.800M10.400 4.800 13.600 8l-3.200 3.200M13.400 8H6",
  plug: "M5.600 1.800v3.400M10.400 1.800v3.400M3.600 5.200h8.800v2.200A4.400 4.400 0 0 1 8 11.800a4.400 4.400 0 0 1-4.400-4.400zM8 11.800v2.600",
  link: "M6.600 9.400a2.700 2.700 0 0 0 3.900 0l2.700-2.700a2.700 2.700 0 0 0-3.900-3.900l-1 1M9.400 6.600a2.700 2.700 0 0 0-3.900 0L2.800 9.300a2.700 2.700 0 0 0 3.900 3.900l1-1",
  copy: "M5.400 5.400h8.200v8.200H5.400zM10.600 5.200V2.400H2.400v8.200h2.800",
  pulse: "M1.500 8h3l2-4.500 3 9 2-4.500h3",
  broken:
    "M6.200 3.800 7.600 2.400a2.900 2.900 0 0 1 4.100 4.100L10.300 7.900M9.800 12.200l-1.400 1.400a2.900 2.900 0 0 1-4.100-4.100L5.700 8.100M2 4.600l1.800.600M4.800 2l.600 1.800M14 11.400l-1.800-.600M11.200 14l-.600-1.800",
  clock: "M14.200 8a6.200 6.200 0 1 1-12.400 0 6.200 6.200 0 1 1 12.400 0M8 4.600V8l2.400 1.500",
  back: "M6 3.200 2.800 6.400 6 9.600M3 6.400h6.400a3.800 3.800 0 0 1 0 7.600H7",
  left: "M9.800 3.200 5 8l4.800 4.800",
  right: "M6.200 3.200 11 8l-4.800 4.800",
  trash:
    "M2.600 4.400h10.800M6 4.200V2.400h4v1.800M4 4.600l.700 9h6.600l.700-9M6.800 7.200v3.800M9.200 7.200v3.800",
  layers:
    "M8 1.900 14.400 5.200 8 8.500 1.600 5.200zM1.800 8.400 8 11.600l6.200-3.200M1.800 11.400 8 14.500l6.200-3.100",
  chip: "M4.400 4.400h7.200v7.200H4.400zM6.400 1.800v2.600M9.600 1.800v2.600M6.400 11.600v2.600M9.600 11.600v2.600M1.800 6.400h2.600M1.800 9.600h2.600M11.600 6.400h2.600M11.600 9.600h2.600",
} as const;

export type IconKind = keyof typeof PATHS;

export function Icon({ kind }: { readonly kind: IconKind }) {
  return (
    <svg class="icon" viewBox="0 0 16 16" aria-hidden="true">
      <path d={PATHS[kind]} />
    </svg>
  );
}

interface IconButtonProps {
  readonly kind: IconKind;
  readonly label: string;
  readonly on?: boolean;
  readonly busy?: boolean;
  readonly danger?: boolean;
  readonly disabled?: boolean;
  readonly onClick: () => void;
}

export function IconButton({
  kind,
  label,
  on,
  busy = false,
  danger = false,
  disabled = false,
  onClick,
}: IconButtonProps) {
  return (
    <button
      type="button"
      class={`icon-button ${on === true ? "on" : ""} ${busy ? "busy" : ""} ${danger ? "danger" : ""}`}
      title={label}
      aria-label={label}
      aria-pressed={on}
      disabled={busy || disabled}
      onClick={onClick}
    >
      <Icon kind={kind} />
    </button>
  );
}

interface StatProps {
  readonly kind: IconKind;
  readonly label: string;
  readonly tone?: string;
  readonly small?: boolean;
  readonly children: ComponentChildren;
}

export function Stat({ kind, label, tone = "", small = false, children }: StatProps) {
  return (
    <span class={`stat ${small ? "small-stat" : ""} ${tone}`} role="group" title={label} aria-label={label}>
      <Icon kind={kind} />
      {small ? children : <b>{children}</b>}
    </span>
  );
}
