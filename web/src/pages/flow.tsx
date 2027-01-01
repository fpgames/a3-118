import { Fragment } from "preact";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import type { OrderView } from "../generated/protocol.ts";
import { cells, clock, isUnstarted, lastOf, mood, status, verdict, type Cell } from "../model/order.ts";
import { usePhone } from "../parts/hooks.ts";

const SIGNS: Readonly<Partial<Record<Cell, string>>> = { done: "✓", bad: "!" };

interface Arc {
  readonly path: string;
  readonly head: string;
  readonly label: string;
  readonly x: number;
  readonly y: number;
}

interface FlowProps {
  readonly order: OrderView;
  readonly nowMs: number;
  readonly chosen: string;
  readonly choose: (step: string) => void;
}

export function Flow({ order, nowMs, chosen, choose }: FlowProps) {
  const [phone, row] = [usePhone(), useRef<HTMLDivElement>(null)];
  const [arcs, setArcs] = useState<readonly Arc[]>([]);
  const { steps } = order.pipeline;
  const paired = order.attempts.flatMap(({ step, back, verdict: how }) =>
    how === "rejected" && typeof back === "string" ? [`${step} ${back}`] : [],
  );
  const pairs = [...Map.groupBy(paired, (pair) => pair)].map(([pair, all]) => ({ pair, times: all.length }));
  const key = JSON.stringify(pairs);
  useLayoutEffect(() => {
    const element = row.current;
    if (!element) return undefined;
    const measure = (): void => {
      setArcs(pairs.flatMap(({ pair, times }, index) => arc(element, pair, times, index, phone)));
    };
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [key, phone]);
  const room = phone || pairs.length === 0 ? {} : { paddingBottom: `${38 + pairs.length * 24}px` };
  return (
    <div class="flow" ref={row} style={room}>
      {steps.map((step, index) => (
        <Fragment key={step.id}>
          {index > 0 && <i class="arrow" aria-hidden="true" />}
          <Node
            id={step.id}
            place={index + 1}
            name={step.name}
            cell={cells(order)[index] ?? "rest"}
            about={say(order, step.id, step.human, step.team, nowMs)}
            chosen={chosen === step.id}
            choose={choose}
          />
        </Fragment>
      ))}
      <svg class="shapes backs" aria-hidden="true">
        {arcs.map(({ path, head, label, x, y }) => (
          <g key={path}>
            <path d={path} stroke-dasharray="8 6" />
            <path d={head} />
            {!phone && (
              <text x={x} y={y}>
                {label}
              </text>
            )}
          </g>
        ))}
      </svg>
    </div>
  );
}

function say(order: OrderView, id: string, human: boolean, team: boolean, nowMs: number): string {
  const [last, who] = [lastOf(order, id), human ? "你" : team ? "协同会话" : "主会话"];
  if (order.step === id && order.state.kind === "working" && mood(order) === "working") {
    const number = order.attempts.filter((attempt) => attempt.step === id).length + 1;
    return `第 ${number} 次 · 在做 ${clock(nowMs - order.state.since_ms)}`;
  }
  if (order.step === id && mood(order) === "asking" && !isUnstarted(order)) return status(order, nowMs);
  if (!last) return human ? "停下来等你" : who;
  return human
    ? last.note === ""
      ? verdict(last)
      : last.note
    : `第 ${last.number} 次${verdict(last)} · ${who}`;
}

function arc(row: HTMLElement, pair: string, times: number, index: number, phone: boolean): readonly Arc[] {
  const [from, to] = pair.split(" ").map((id) => row.querySelector<HTMLElement>(`[data-step="${id}"]`));
  if (!from || !to) return [];
  const label = `退回 ${times} 次`;
  if (phone) {
    const x = to.offsetLeft - 3;
    const [bottom, top] = [from.offsetTop + from.offsetHeight / 2, to.offsetTop + to.offsetHeight / 2];
    const left = x - 18 - index * 7;
    const path = `M${x} ${bottom}H${left}V${top}H${x - 2}`;
    return [{ path, head: `M${x - 10} ${top - 7}l9 7-9 7`, label, x: 0, y: 0 }];
  }
  const y = from.offsetTop + from.offsetHeight + 8;
  const low = y + 20 + index * 24;
  const [right, left] = [
    from.offsetLeft + from.offsetWidth / 2,
    to.offsetLeft + to.offsetWidth / 2 + index * 16,
  ];
  const [middle, half] = [(right + left) / 2, label.length * 8 + 14];
  const path = `M${right} ${y}V${low}H${middle + half}M${middle - half} ${low}H${left}V${y + 4}`;
  return [{ path, head: `M${left - 8} ${y + 13}l8-10 8 10`, label, x: middle, y: low + 6 }];
}

interface NodeProps {
  readonly id: string;
  readonly place: number;
  readonly name: string;
  readonly about: string;
  readonly cell: Cell;
  readonly chosen: boolean;
  readonly choose: (step: string) => void;
}

function Node({ id, place, name, about, cell, chosen, choose }: NodeProps) {
  return (
    <button
      type="button"
      data-step={id}
      class={`node ${cell} ${chosen ? "chosen" : ""}`}
      aria-pressed={chosen}
      onClick={() => {
        choose(id);
      }}
    >
      <i aria-hidden="true">{SIGNS[cell] ?? place}</i>
      <span>
        <b>{name}</b>
        <small>{about}</small>
      </span>
    </button>
  );
}
