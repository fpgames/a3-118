const SIGNS = {
  wait: "M4 2h8M4 14h8M5 2c0 4 6 4 6 6s-6 2-6 6M11 2c0 4-6 4-6 6s6 2 6 6",
  same: "M2.5 5.5h7v8h-7zM6.5 5.5v-3h7v8h-4",
  touch: "M1.5 5h6.5M5.5 2.5 8 5 5.5 7.5M14.5 11H8M10.5 8.5 8 11l2.500 2.5",
  unclear: "M5 5.600a3 3 0 1 1 4.400 2.650C8.400 8.800 8 9.400 8 10.400M8 13.400v.1",
  pipeline: "M4 14V2M4 10.500h4a4 4 0 0 0 4-4V3M9.500 5.500 12 3l2.500 2.500",
} as const;

export type SignKind = keyof typeof SIGNS;

export function Sign({ kind }: { readonly kind: SignKind }) {
  return (
    <svg class={`sign ${kind}`} viewBox="0 0 16 16" aria-hidden="true">
      <path d={SIGNS[kind]} />
    </svg>
  );
}
