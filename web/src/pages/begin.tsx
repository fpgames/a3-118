import type { ComponentChildren } from "preact";
import { BEGIN, type BeginStep } from "../model/steps.ts";
import { Rail } from "../parts/rail.tsx";

interface BeginProps {
  readonly now: BeginStep;
  readonly title: string;
  readonly hint?: string;
  readonly children?: ComponentChildren;
}

export function Begin({ now, title, hint, children }: BeginProps) {
  return (
    <section class="panel begin">
      <Rail label="开工前到哪一步" steps={BEGIN} now={now} />
      <h2>{title}</h2>
      {hint !== undefined && <p class="hint">{hint}</p>}
      {children}
    </section>
  );
}
