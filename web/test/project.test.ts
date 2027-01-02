import { expect, test } from "vitest";
import type { Lent, MachineView, ProjectView } from "../src/generated/protocol.ts";
import {
  STARTER,
  busyness,
  giving,
  inOrder,
  isReady,
  jobs,
  landing,
  narrowed,
  preparation,
  readiness,
  route,
  shelves,
  takes,
} from "../src/model/project.ts";
import { within } from "../src/parts/here.ts";

const GAME = "someone/game";
const project = (more: Partial<ProjectView> = {}): ProjectView => ({
  repo: GAME,
  repo_url: `https://github.com/${GAME}`,
  admin: true,
  working: 0,
  asking: 0,
  waiting: [],
  doing: [],
  machines: [],
  online: 0,
  pipelines: ["开发"],
  ...more,
});
const machine = (lent: Partial<Lent> = {}, more: Partial<MachineView> = {}): MachineView => ({
  machine: "mac-7",
  online: true,
  tuning: { enabled: true, slots: 3 },
  doing: [],
  projects: [{ repo: GAME, project: { kind: "ready" }, ...lent }],
  ...more,
});
const steps = (one: MachineView) =>
  one.projects.flatMap((lent) => preparation(one, lent, 60_000)).map(({ name, state }) => `${name} ${state}`);

test("地址里写着在哪个项目、看什么", () => {
  expect(route("/r/someone/game/o/12")).toEqual({ project: GAME, kind: "o", id: "12" });
  expect(route("/r/someone/game")).toEqual({ project: GAME, kind: "", id: "" });
  expect(route("/machines")).toEqual({ kind: "machines", id: "" });
  expect(route("/r/someone")).toEqual({ kind: "", id: "" });
  expect([within(GAME, "/"), within(GAME, "/o/1"), within("", "/o/1")]).toEqual([
    "/r/someone/game",
    "/r/someone/game/o/1",
    "/o/1",
  ]);
});

test("只有一个项目就直接进去，旧的链接也认得；有几个就先看列表", () => {
  const [one, two] = [project(), project({ repo: "someone/tool" })];
  expect(landing("/", [one])).toBe("/r/someone/game");
  expect(landing("/o/12", [one])).toBe("/r/someone/game/o/12");
  expect(landing("/pipelines/dev", [one])).toBe("/r/someone/game/pipelines/dev");
  expect(landing("/", [one, two])).toBeUndefined();
  expect(landing("/o/12", [one, two])).toBe("/");
  for (const path of ["/projects", "/machines", "/r/someone/game"])
    expect(landing(path, [one])).toBeUndefined();
});

test("等人的项目排前面，再是正在做的", () => {
  const all = [
    project({ repo: "a/zebra" }),
    project({ repo: "a/busy", working: 2 }),
    project({ repo: "a/asks", asking: 1, working: 1 }),
    project({ repo: "b/apple" }),
  ];
  expect(inOrder(all).map(({ repo }) => repo)).toEqual(["a/asks", "a/busy", "b/apple", "a/zebra"]);
  expect(all.map(busyness)).toEqual(["没有在做的", "2 张在做", "1 张在做，1 张在等人", "没有在做的"]);
});

test("能加的项目按主人分开，搜得到", () => {
  const choice = (repo: string) => ({ repo, private: true, added: false });
  const all = [choice("a/game"), choice("a/tool"), choice("b/Game-2")];
  expect(shelves(all, "").map(({ owner, choices }) => [owner, choices.length])).toEqual([
    ["a", 2],
    ["b", 1],
  ]);
  expect(shelves(all, " game ").flatMap(({ choices }) => choices.map(({ repo }) => repo))).toEqual([
    "a/game",
    "b/Game-2",
  ]);
  expect(shelves(all, "没有")).toEqual([]);
});

test("机器准备到哪一步，差什么，都写出来", () => {
  const checks = [
    { what: "Node.js", verdict: "passed", note: "24" },
    { what: "编译器", verdict: "failed", note: "要 23" },
  ] as const;
  const fit = (state: "checking" | "fit" | "lacking", more = {}) => ({ fit: { state, at_ms: 0, ...more } });
  expect(steps(machine({}, { online: false }))).toEqual(["等它连上 later"]);
  expect(steps(machine({ project: null }))).toEqual(["拉项目 going"]);
  expect(steps(machine({ project: { kind: "broken", reason: "断网" } }))).toEqual(["拉项目 bad"]);
  expect(steps(machine())).toEqual(["拉项目 done"]);
  expect(steps(machine(fit("checking")))).toEqual(["拉项目 done", "装依赖、查工具 going"]);
  expect(steps(machine(fit("fit")))).toEqual(["拉项目 done", "要的东西都齐了 done"]);
  expect(steps(machine(fit("lacking", { checks: [...checks], note: "缺编译器" })))).toEqual([
    "拉项目 done",
    "Node.js done",
    "编译器 bad",
    "还差东西 bad",
  ]);
});

test("准备好的才算能接活", () => {
  const cases: readonly [MachineView, string, boolean][] = [
    [machine(), "准备好了，可以接活", true],
    [machine({ fit: { state: "lacking", at_ms: 0 } }), "还差东西，先不派活", false],
    [machine({ fit: { state: "checking", at_ms: 0 } }), "正在准备", false],
    [machine({ project: { kind: "broken", reason: "断网" } }), "项目没拉下来", false],
    [machine({}, { tuning: { enabled: false, slots: 1 } }), "暂停接活", true],
    [machine({}, { online: false }), "不在线", true],
  ];
  for (const [one, text, ready] of cases) {
    const lent = one.projects[0];
    expect([lent && readiness(one, lent), isReady(lent)]).toEqual([text, ready]);
  }
});

test("改给哪几台机器时，原来选好的流水线还在", () => {
  const picky = machine({ pipelines: ["dev"] });
  const fresh = machine({}, { machine: "win-1", projects: [] });
  expect(giving([picky, fresh], GAME, new Set(["mac-7", "win-1"]))).toEqual([
    { machine: "mac-7", pipelines: ["dev"] },
    { machine: "win-1" },
  ]);
  expect(giving([picky, fresh], GAME, new Set())).toEqual([]);
  const other = { ...fresh, projects: [{ repo: GAME }] };
  expect(narrowed([picky, other, fresh], GAME, "win-1", ["dev"])).toEqual([
    { machine: "mac-7", pipelines: ["dev"] },
    { machine: "win-1", pipelines: ["dev"] },
  ]);
  expect(narrowed([picky], GAME, "mac-7", undefined)).toEqual([{ machine: "mac-7" }]);
  expect([
    takes({ repo: GAME }, [STARTER]),
    takes({ repo: GAME, pipelines: ["dev", "old"] }, [STARTER]),
  ]).toEqual(["全部", "开发、已经删掉的一条"]);
  expect(STARTER.steps.map(({ name }) => name)).toEqual(["写代码", "你验收"]);
});

test("卡片上先放等你的，再放正在做的，最多三张", () => {
  const one = (order: number) => ({ order, title: `第 ${order} 张`, step: "写代码" });
  const busy = project({ waiting: [one(7)], doing: [one(3), one(4), one(5)] });
  expect(jobs(busy).map(({ order, yours }) => [order, yours])).toEqual([
    [7, true],
    [3, false],
    [4, false],
  ]);
  expect(jobs(project())).toEqual([]);
});
