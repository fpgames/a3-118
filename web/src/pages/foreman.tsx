import type { AdviceKind, OrderView } from "../generated/protocol.ts";
import { advised, status } from "../model/order.ts";
import { Big, Small } from "../parts/button.tsx";
import { useHere } from "../parts/here.ts";
import { Icon } from "../parts/icon.tsx";
import { Sign } from "../parts/sign.tsx";
import type { Question } from "./ask.tsx";

const MAIN: Readonly<Partial<Record<AdviceKind, "say" | "retry" | "hand" | "cancel">>> = {
  belongs: "hand",
  same: "cancel",
  unclear: "say",
  failed: "retry",
};
const WORDS = { say: "补充一句", retry: "再看一遍", cancel: "不做了" } as const;

interface ForemanProps {
  readonly order: OrderView;
  readonly repo: string;
  readonly nowMs: number;
  readonly pipeline: string | undefined;
  readonly ask: (question: Question) => () => void;
}

export function Foreman({ order, repo, nowMs, pipeline, ask }: ForemanProps) {
  const here = useHere();
  const { state, look, can } = order;
  const advice = look?.advice;
  if (state.kind === "looking" || !advice)
    return (
      <section class="banner foreman">
        <Sign kind="look" />
        <div>
          <h2>{status(order, nowMs)}</h2>
        </div>
        <div class="doings">
          <Small onClick={ask("start")}>直接开工</Small>
        </div>
      </section>
    );
  const { kind, about, ours, reason } = advice;
  const title = state.kind === "waiting" ? status(order, nowMs) : advised(advice);
  const where = ours ? here(`/o/${about ?? ""}`) : `${repo}/pull/${about ?? ""}`;
  const first = MAIN[kind];
  const main = first !== undefined && can.includes(first) ? first : undefined;
  const words = { ...WORDS, hand: `转给 #${about ?? ""}` };
  return (
    <section class="banner foreman">
      <Sign kind={kind} />
      <div>
        <h2>
          {typeof about === "number" ? (
            <a href={where} target="_blank" rel="noreferrer">
              {title}
            </a>
          ) : (
            title
          )}
        </h2>
        <p>{reason}</p>
        {pipeline !== undefined && (
          <span class="stat small-stat" title="更适合走这条流水线">
            <Icon kind="flow" />
            {pipeline}
          </span>
        )}
      </div>
      <div class="doings">
        <Small onClick={ask("start")}>直接开工</Small>
        {main !== "hand" && can.includes("hand") && <Small onClick={ask("hand")}>{words.hand}</Small>}
        {main !== undefined && <Big onClick={ask(main)}>{words[main]}</Big>}
      </div>
    </section>
  );
}
