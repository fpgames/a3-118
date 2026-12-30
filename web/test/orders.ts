import type { AttemptView, OrderView, PipelineView } from "../src/generated/protocol.ts";

export const PIPELINE: PipelineView = {
  id: "poster",
  name: "出图",
  when: "",
  max_back: 3,
  steps: [
    { id: "sketch", name: "草图", human: false, team: false, output: ["image"] },
    { id: "pick", name: "挑一张", human: true, team: false, back: "sketch" },
    { id: "check", name: "检查", human: false, team: true, back: "sketch" },
  ],
};

export function order(number: number, more: Partial<OrderView> = {}): OrderView {
  return {
    number,
    key: `order-${String(number).padStart(12, "0")}`,
    title: `第 ${number} 张`,
    want: "一盏灯",
    skip: "无",
    done: "看得出是灯",
    by: "someone",
    pipeline: PIPELINE,
    step: "sketch",
    state: { kind: "queued" },
    paused: false,
    can: [],
    attempts: [],
    placed_at_ms: 1_000,
    ...more,
  };
}

export function attempt(step: string, number: number, more: Partial<AttemptView> = {}): AttemptView {
  return {
    step,
    number,
    run: `run-${step}-${number}`,
    verdict: "passed",
    note: "好了",
    at_ms: 2_000,
    ...more,
  };
}
