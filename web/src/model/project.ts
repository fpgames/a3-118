import type {
  Choice,
  GiveMachine,
  Lent,
  MachineView,
  PipelineView,
  ProjectView,
} from "../generated/protocol.ts";
import { ago } from "./order.ts";

export interface Route {
  readonly project?: string;
  readonly kind: string;
  readonly id: string;
}

export interface Step {
  readonly name: string;
  readonly state: "done" | "going" | "bad" | "later";
  readonly note?: string;
}

export interface Shelf {
  readonly owner: string;
  readonly choices: readonly Choice[];
}

const ROOMS: ReadonlySet<string> = new Set(["o", "p", "pipelines"]);

export function route(path: string): Route {
  const parts = path.split("/").slice(1);
  if (parts[0] !== "r") return { kind: parts[0] ?? "", id: parts[1] ?? "" };
  const [, owner = "", name = "", kind = "", id = ""] = parts;
  return owner === "" || name === "" ? { kind: "", id: "" } : { project: `${owner}/${name}`, kind, id };
}

export function landing(path: string, projects: readonly ProjectView[]): string | undefined {
  const { project, kind } = route(path);
  if (project !== undefined || (kind !== "" && !ROOMS.has(kind))) return undefined;
  const only = projects.length === 1 ? projects[0] : undefined;
  if (only) return `/r/${only.repo}${path === "/" ? "" : path}`;
  return kind === "" ? undefined : "/";
}

export const owner = (repo: string): string => repo.split("/")[0] ?? "";
export const short = (repo: string): string => repo.split("/")[1] ?? repo;

export function inOrder(projects: readonly ProjectView[]): readonly ProjectView[] {
  return projects.toSorted(
    (one, other) =>
      other.asking - one.asking ||
      other.working - one.working ||
      short(one.repo).localeCompare(short(other.repo)),
  );
}

export interface Job {
  readonly order: number;
  readonly title: string;
  readonly step: string;
  readonly yours: boolean;
}

export const JOBS_SHOWN = 3;

export function jobs({ waiting, doing }: ProjectView): readonly Job[] {
  const yours = waiting.map((one) => ({ ...one, yours: true }));
  return [...yours, ...doing.map((one) => ({ ...one, yours: false }))].slice(0, JOBS_SHOWN);
}

export function busyness({ working, asking }: ProjectView): string {
  const parts = [
    ...(working > 0 ? [`${working} 张在做`] : []),
    ...(asking > 0 ? [`${asking} 张在等人`] : []),
  ];
  return parts.length === 0 ? "没有在做的" : parts.join("，");
}

export function shelves(choices: readonly Choice[], words: string): readonly Shelf[] {
  const wanted = words.trim().toLowerCase();
  const found = choices.filter(({ repo }) => repo.toLowerCase().includes(wanted));
  const owners = [...new Set(found.map(({ repo }) => owner(repo)))];
  return owners.map((name) => ({ owner: name, choices: found.filter(({ repo }) => owner(repo) === name) }));
}

export const lentTo = (machine: MachineView, repo: string): Lent | undefined =>
  machine.projects.find((lent) => lent.repo === repo);

export function isReady(lent: Lent | undefined): boolean {
  return lent?.project?.kind === "ready" && (lent.fit?.state ?? "fit") === "fit";
}

export function preparation(machine: MachineView, lent: Lent, nowMs: number): readonly Step[] {
  const { project, fit } = lent;
  if (!machine.online) return [{ name: "等它连上", state: "later" }];
  if (project?.kind === "broken")
    return [{ name: "拉项目", state: "bad", note: `${project.reason}。它会自己再试` }];
  if (project?.kind !== "ready") return [{ name: "拉项目", state: "going" }];
  const pulled: Step = { name: "拉项目", state: "done" };
  if (!fit) return [pulled];
  if (fit.state === "checking")
    return [pulled, { name: "装依赖、查工具", state: "going", note: `开始于${ago(fit.at_ms, nowMs)}` }];
  const checks = (fit.checks ?? []).map(({ what, verdict, note = "" }): Step => {
    const state = verdict === "passed" ? "done" : "bad";
    return note === "" ? { name: what, state } : { name: what, state, note };
  });
  if (fit.state === "fit") return [pulled, ...(checks.length > 0 ? checks : [ALL_THERE])];
  const missing: Step = { name: "还差东西", state: "bad", ...(fit.note ? { note: fit.note } : {}) };
  return [pulled, ...checks, missing];
}

const ALL_THERE: Step = { name: "要的东西都齐了", state: "done" };

export function readiness(machine: MachineView, lent: Lent): string {
  if (!machine.online) return "不在线";
  if (!machine.tuning.enabled) return "暂停接活";
  if (isReady(lent)) return "准备好了，可以接活";
  if (lent.project?.kind === "broken") return "项目没拉下来";
  return lent.fit?.state === "lacking" ? "还差东西，先不派活" : "正在准备";
}

export function takes({ pipelines: only }: Lent, all: readonly PipelineView[]): string {
  if (!only) return "全部";
  return only.map((id) => all.find((one) => one.id === id)?.name ?? "已经删掉的一条").join("、");
}

export function narrowed(
  machines: readonly MachineView[],
  repo: string,
  about: string,
  only: readonly string[] | undefined,
): GiveMachine[] {
  const given = machines.filter((machine) => lentTo(machine, repo));
  const all = giving(given, repo, new Set(given.map(({ machine }) => machine)));
  return all.map((one) => {
    if (one.machine !== about) return one;
    return only === undefined ? { machine: about } : { machine: about, pipelines: [...only] };
  });
}

export function giving(
  machines: readonly MachineView[],
  repo: string,
  chosen: ReadonlySet<string>,
): GiveMachine[] {
  return machines
    .filter(({ machine }) => chosen.has(machine))
    .map((machine) => {
      const only = lentTo(machine, repo)?.pipelines;
      return { machine: machine.machine, ...(only ? { pipelines: only } : {}) };
    });
}

export const STARTER: PipelineView = {
  id: "dev",
  name: "开发",
  when: "要改代码",
  max_back: 3,
  steps: [
    { id: "write", name: "写代码", human: false, team: false, output: ["code"] },
    { id: "accept", name: "你验收", human: true, team: false, back: "write" },
  ],
};
