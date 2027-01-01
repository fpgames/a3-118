import type { AdviceKind } from "../generated/protocol.ts";

const SIGNS: Readonly<Record<AdviceKind | "look", string>> = {
  look: "M1.5 8S4 3.500 8 3.500 14.500 8 14.500 8 12 12.500 8 12.500 1.500 8 1.500 8M10 8a2 2 0 1 1-4 0 2 2 0 1 1 4 0",
  go: "M3 8.500l3.500 3.500L13 4.500",
  belongs: "M2 3h12v8H7l-3 3v-3H2z",
  same: "M2.500 5.500h7v8h-7zM6.500 5.500v-3h7v8h-4",
  wait: "M4 2h8M4 14h8M5 2c0 4 6 4 6 6s-6 2-6 6M11 2c0 4-6 4-6 6s6 2 6 6",
  clash: "M1.500 8H6M4 5.500 6.500 8 4 10.500M14.500 8H10M12 5.500 9.500 8 12 10.500M8 2.500v11",
  unclear: "M5 5.600a3 3 0 1 1 4.400 2.650C8.400 8.800 8 9.400 8 10.400M8 13.400v.1",
  failed: "M8 2 14.500 13.500H1.500zM8 6.500v3.500M8 12v.1",
};

export type SignKind = keyof typeof SIGNS;

export function Sign({ kind }: { readonly kind: SignKind }) {
  return (
    <svg class={`sign ${kind}`} viewBox="0 0 16 16" aria-hidden="true">
      <path d={SIGNS[kind]} />
    </svg>
  );
}
