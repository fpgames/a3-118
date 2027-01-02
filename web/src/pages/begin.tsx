import type { ComponentChildren } from "preact";
import { BEGIN, type BeginStep } from "../model/steps.ts";
import { Rail } from "../parts/rail.tsx";

interface BeginProps {
  readonly now: BeginStep;
  readonly done: readonly BeginStep[];
  readonly children: ComponentChildren;
}

export function Begin({ now, done, children }: BeginProps) {
  return (
    <section class="panel begin">
      <Rail label="开工前到哪一步" steps={BEGIN} now={now} done={done} />
      {children}
    </section>
  );
}
