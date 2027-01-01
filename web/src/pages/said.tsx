import type { RemarkView } from "../generated/protocol.ts";
import { Light } from "../parts/light.tsx";

export function Said({ remarks }: { readonly remarks: readonly RemarkView[] }) {
  if (remarks.length === 0) return null;
  return (
    <section class="said" aria-label="下单以后又说的">
      {remarks.map(({ number, by, text, seen }) => (
        <p key={number}>
          <Light kind={seen ? "passed" : "waiting"} label={seen ? "看到了" : "还没看到"} />
          <span>
            <b>{by}</b>
            {text}
          </span>
        </p>
      ))}
    </section>
  );
}
