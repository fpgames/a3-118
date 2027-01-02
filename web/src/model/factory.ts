import type {
  MachineView,
  Model,
  PipelineView,
  Proposal,
  SkillText,
  StepView,
  Tuning,
} from "../generated/protocol.ts";
import { ago } from "./order.ts";

export interface Flaw {
  readonly step?: number;
  readonly field: "pipeline" | "name" | "skill" | "back" | "place" | "output";
  readonly text: string;
}

export interface Draft {
  readonly pipeline: PipelineView;
  readonly skills: Readonly<Record<string, string>>;
  readonly removed: Readonly<Record<string, string>>;
}

const EFFORTS: Readonly<Record<string, string>> = {
  minimal: "最低",
  low: "低",
  medium: "中",
  high: "高",
  xhigh: "很高",
  max: "最高",
  ultra: "极致",
  persistent: "一直想",
};
const READY = {
  ready: "在线，接活中",
  preparing: "在线，正在准备项目",
  broken: "在线，项目没准备好，先不派活",
} as const;
const NAME = /^[a-z0-9-]{1,32}$/u;
const LETTERS = "abcdefghijklmnopqrstuvwxyz0123456789";
const MOST_STEPS = 20;
export const USUAL_LIMIT = 3;

export const slotsText = ({ slots }: Tuning): string =>
  typeof slots === "number" ? `最多 ${slots} 张` : "不限";
export const MOST_BACK = 20;

export const effortName = (id: string, name = id): string => (name === id ? (EFFORTS[id] ?? id) : name);

export function modelText(model: Model | null | undefined): string | undefined {
  if (!model) return undefined;
  const effort = model.effort === "" ? [] : [effortName(model.effort)];
  return [model.name, ...effort, ...(model.fast === "off" ? [] : ["Fast"])].join(" · ");
}

export function away({ online, seen_at_ms: seen }: MachineView, nowMs: number): string | undefined {
  if (online) return undefined;
  return typeof seen === "number" ? ago(seen, nowMs) : "还没连上过";
}

export function standing(machine: MachineView, nowMs: number): string {
  if (machine.online && !machine.tuning.enabled) return "在线，暂停接活";
  if (machine.online) return READY[machine.project?.kind ?? "ready"];
  if (typeof machine.seen_at_ms !== "number") return "还没连上过";
  return `离线，${ago(machine.seen_at_ms, nowMs)}还在`;
}

const LONGEST_NAME = 32;

function plainName(computer: string): string {
  const parted = computer.replace(/([a-z])([A-Z])/gu, "$1-$2").toLowerCase();
  const plain = parted.replace(/[^a-z0-9]+/gu, "-").replace(/^-+|-+$/gu, "");
  return plain.slice(0, LONGEST_NAME - 3).replace(/-+$/u, "");
}

export function freeName(taken: readonly string[], computer?: string | null): string {
  const base = plainName(computer ?? "");
  const usable = /[-0-9]/u.test(base);
  if (usable && !taken.includes(base)) return base;
  let number = usable ? 2 : 1;
  const numbered = (): string => `${base === "" ? "pc" : base}-${number}`;
  while (taken.includes(numbered())) number += 1;
  return numbered();
}

export function freshId(prefix: "p" | "s"): string {
  const bytes = crypto.getRandomValues(new Uint8Array(6));
  return `${prefix}-${[...bytes].map((byte) => LETTERS[byte % LETTERS.length] ?? "a").join("")}`;
}

export const draftOf = (pipeline: PipelineView): Draft => ({ pipeline, skills: {}, removed: {} });

export function blank(): Draft {
  const step: StepView = { id: freshId("s"), name: "做", human: false, team: false };
  return draftOf({ id: freshId("p"), name: "", when: "", max_back: 3, steps: [step] });
}

export const copyOf = (pipeline: PipelineView): Draft =>
  draftOf({ ...pipeline, id: freshId("p"), name: `${pipeline.name}（副本）` });

const withSteps = (draft: Draft, steps: readonly StepView[]): Draft => ({
  ...draft,
  pipeline: { ...draft.pipeline, steps: [...steps] },
});

export function addStep(draft: Draft): Draft {
  const { steps } = draft.pipeline;
  if (steps.length >= MOST_STEPS) return draft;
  return withSteps(draft, [...steps, { id: freshId("s"), name: "", human: false, team: false }]);
}

export function removeStep(draft: Draft, index: number): Draft {
  const gone = draft.pipeline.steps[index];
  if (!gone) return draft;
  const kept = draft.pipeline.steps.filter((_, at) => at !== index);
  return withSteps({ ...draft, removed: { ...draft.removed, [gone.id]: gone.name } }, kept);
}

export function moveStep(draft: Draft, from: number, to: number): Draft {
  const steps = [...draft.pipeline.steps];
  if (to < 0 || to >= steps.length) return draft;
  const [moved] = steps.splice(from, 1);
  if (!moved) return draft;
  steps.splice(to, 0, moved);
  return withSteps(draft, steps);
}

export function changeStep(draft: Draft, index: number, more: Partial<StepView>): Draft {
  const change = (step: StepView): StepView => {
    const next = { ...step, ...more };
    if (!next.human) return next;
    const { id, name, back } = next;
    return { id, name, human: true, team: false, ...(back === undefined ? {} : { back }) };
  };
  return withSteps(
    draft,
    draft.pipeline.steps.map((step, at) => (at === index ? change(step) : step)),
  );
}

export const backTargets = ({ steps }: PipelineView, index: number): readonly StepView[] =>
  steps.slice(0, index).filter((step) => !step.human);

export function flaws(draft: Draft, saved: readonly SkillText[]): readonly Flaw[] {
  const { pipeline, skills, removed } = draft;
  const found: Flaw[] = [];
  if (pipeline.name.trim() === "") found.push({ field: "pipeline", text: "给这条流水线起个名字" });
  if (pipeline.steps.length === 0) found.push({ field: "pipeline", text: "至少要有一步" });
  pipeline.steps.forEach((step, index) => {
    const which = `第 ${index + 1} 步`;
    const called = step.name.trim() === "" ? which : `${which}「${step.name}」`;
    const wrong = (field: Flaw["field"], text: string): void => {
      found.push({ step: index, field, text });
    };
    if (step.name.trim() === "") wrong("name", `${which}没写名字`);
    if (step.human && index === 0) wrong("place", "第 1 步不能停下来等你看，这时还没有东西可看");
    if (step.team && step.output?.includes("code") === true)
      wrong("output", `${called}由协同会话做，不能交代码，代码由主会话交`);
    if (typeof step.back === "string" && !backTargets(pipeline, index).some(({ id }) => id === step.back)) {
      const at = pipeline.steps.findIndex(({ id }) => id === step.back);
      const target = pipeline.steps[at];
      const name = target?.name ?? removed[step.back] ?? step.back;
      const why = !target ? "已经删了" : target.human ? "是停下来等你看的" : "排到它后面去了";
      wrong("back", `${called}没通过要退回到「${name}」，可「${name}」${why}`);
    }
    if (typeof step.skill !== "string") return;
    const text = skills[step.skill] ?? saved.find(({ name }) => name === step.skill)?.text;
    if (!NAME.test(step.skill))
      wrong("skill", `${called}的 Skill 名字不对，只能用小写字母、数字和连字符，最多 32 个字`);
    else if (text?.trim() === "") wrong("skill", `${called}的 Skill 还没写怎么做`);
  });
  return found;
}

export function isChanged(
  draft: Draft,
  saved: PipelineView | undefined,
  skills: readonly SkillText[],
): boolean {
  if (JSON.stringify(saved) !== JSON.stringify(draft.pipeline)) return true;
  return changedSkills(draft, skills).length > 0;
}

export function changedSkills(draft: Draft, saved: readonly SkillText[]): readonly SkillText[] {
  const used = new Set(draft.pipeline.steps.map((step) => step.skill));
  return Object.entries(draft.skills)
    .filter(([name, text]) => used.has(name) && saved.find((skill) => skill.name === name)?.text !== text)
    .map(([name, text]) => ({ name, text }));
}

export function sharedBy(
  skill: string,
  pipelines: readonly PipelineView[],
  own: Draft,
  step: string,
): string[] {
  const others = pipelines.filter((pipeline) => pipeline.id !== own.pipeline.id);
  return [own.pipeline, ...others].flatMap((pipeline) =>
    pipeline.steps
      .filter((one) => one.skill === skill && !(pipeline === own.pipeline && one.id === step))
      .map((one) => `${pipeline.name}的「${one.name}」`),
  );
}

export function proposalText({ title }: Proposal): string {
  return `有一份改动还没生效：${title.replace(/^(.+?)：/u, "$1「")}」`;
}
