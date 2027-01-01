import { beforeEach, expect, test } from "vitest";
import { CindyError } from "../src/cindy/cindy.ts";
import type {
  Catalog,
  ProjectState,
  Prompt,
  Reply,
  RunResult,
  Tidy,
  Work,
} from "../src/generated/protocol.ts";
import type { Delivery, Heard, Link, LinkState, Wanted } from "../src/link/link.ts";
import { createMachine, type Machine } from "../src/roles/machine.ts";
import { FakeCindy, entry, model, open } from "./fake-cindy.ts";

const ONLINE: LinkState = { kind: "online", server: "a3-118.example.com", machine: "mac" };
const OFFLINE: LinkState = { kind: "offline", server: "a3-118.example.com", reason: "断网" };

type Loose = Omit<Work, "delivers" | "team"> & Partial<Work>;

class FakeLink implements Link {
  readonly coming: Loose[] = [];
  readonly attached: string[] = [];
  readonly dropped: string[] = [];
  readonly answers: Reply[] = [];
  readonly toTidy: Tidy[] = [];
  readonly tidiedRuns: string[] = [];
  readonly heardOf: string[] = [];
  canHear = true;
  readonly looks: string[] = [];
  readonly shown: [string, Catalog][] = [];
  readonly states: ProjectState[] = [];
  readonly prepares: [string, ProjectState][] = [];
  repos: readonly Wanted[] | undefined;
  open: readonly string[] | undefined;
  canAttach = true;
  readonly results: [string, RunResult][] = [];
  readonly waits: number[] = [];
  current = ONLINE;
  delivery: Delivery = { kind: "taken" };

  readonly state = (): LinkState => this.current;
  readonly ready = (): Promise<boolean> => Promise.resolve(true);
  readonly answerLimitBytes = (): number => 1_000;
  next = (waitMs: number): Promise<Heard> => {
    this.waits.push(waitMs);
    const works = this.coming.splice(0).map((work) => ({ delivers: false, team: false, ...work }));
    const heard = {
      works,
      dropped: this.dropped.splice(0),
      looks: this.looks.splice(0),
      replies: this.answers.splice(0),
      remarks: this.said.splice(0),
      tidies: this.toTidy.splice(0),
    };
    const open = this.open;
    this.open = undefined;
    const repos = this.repos;
    this.repos = undefined;
    const place = repos === undefined ? {} : { repos };
    return Promise.resolve({ ...heard, ...place, ...(open === undefined ? {} : { open }) });
  };
  readonly attach = (run: string, session: string): Promise<boolean> => {
    if (this.canAttach) this.attached.push(`${run} ${session}`);
    return Promise.resolve(this.canAttach);
  };
  readonly show = (look: string, catalog: Catalog): Promise<boolean> => {
    this.shown.push([look, catalog]);
    return Promise.resolve(true);
  };
  readonly prepared = (id: string, state: ProjectState): Promise<boolean> => {
    this.states.push(state);
    this.prepares.push([id, state]);
    return Promise.resolve(true);
  };
  readonly prompts: [string, Prompt | undefined][] = [];
  canTell = true;
  readonly prompted = (run: string, prompt: Prompt | undefined): Promise<boolean> => {
    if (this.canTell) this.prompts.push([run, prompt]);
    return Promise.resolve(this.canTell);
  };
  readonly submit = (run: string, result: RunResult): Promise<Delivery> => {
    if (
      this.delivery.kind === "taken" ||
      this.delivery.kind === "refused" ||
      ["failed", "unfit"].includes(result.kind)
    )
      this.results.push([run, result]);
    const failed = ["failed", "unfit"].includes(result.kind) && this.delivery.kind === "incomplete";
    return Promise.resolve(failed ? { kind: "taken" } : this.delivery);
  };
  readonly question = (): Promise<never> => Promise.reject(new Error("这里用不到"));
  readonly heard = (run: string, number: number): Promise<boolean> => {
    if (this.canHear) this.heardOf.push(`${run} ${number}`);
    return Promise.resolve(this.canHear);
  };
  readonly said: Reply[] = [];
  readonly nudges: string[] = [];
  readonly nudged = (run: string, number: number): Promise<boolean> => {
    if (this.canHear) this.nudges.push(`${run} ${number}`);
    return Promise.resolve(this.canHear);
  };
  readonly tidied = (run: string): Promise<boolean> => {
    if (this.canHear) this.tidiedRuns.push(run);
    return Promise.resolve(this.canHear);
  };
  readonly code = (): Promise<never> => Promise.reject(new Error("这里用不到"));
  readonly offer = (): Promise<never> => Promise.reject(new Error("这里用不到"));
  readonly check = (): Promise<never> => Promise.reject(new Error("这里用不到"));
  readonly inputs = (): Promise<never> => Promise.reject(new Error("这里用不到"));
}

let cindy: FakeCindy;
let link: FakeLink;
let machine: Machine;
let now: number;

const restart = (): void => {
  machine = createMachine({ cindy, link, nowMs: () => now });
};
const steps = async (count: number): Promise<void> => {
  for (let step = 0; step < count; step += 1) await machine.step();
};

beforeEach(() => {
  cindy = new FakeCindy();
  link = new FakeLink();
  now = 0;
  restart();
});

test("收到一句话就开会话，答完交回去，然后忘掉", async () => {
  link.coming.push({ run: "r1", text: "你好" });
  await steps(2);
  expect(cindy.sent.get("host-r1")).toMatchObject({ session: "s-1", text: "你好" });
  expect(link.results).toEqual([]);
  cindy.finish("r1", "在");
  await steps(2);
  expect(link.results).toEqual([["r1", { kind: "answered", session: "s-1", answer: "在" }]]);
  expect(cindy.saved).toEqual({ runs: {} });
  expect(link.waits).toEqual([20_000, 2_000, 2_000, 20_000]);
});

test("接着说的话进原来的会话", async () => {
  link.coming.push({ run: "r1", text: "你好" });
  await steps(1);
  cindy.finish("r1", "在");
  await steps(1);
  link.coming.push({ run: "r2", session: "s-1", text: "我上一句说了什么" });
  await steps(1);
  expect(cindy.sent.get("host-r2")?.session).toBe("s-1");
  expect(cindy.sessions.size).toBe(1);
});

test("同一件活发来很多遍，只做一遍", async () => {
  for (let time = 0; time < 3; time += 1) {
    link.coming.push({ run: "r1", text: "你好" }, { run: "r1", text: "你好" });
    await steps(1);
  }
  expect(cindy.sessions.size).toBe(1);
  expect(cindy.sent.size).toBe(1);
  expect(link.results).toEqual([]);
  cindy.finish("r1", "在");
  await steps(1);
  expect(link.results).toEqual([["r1", { kind: "answered", session: "s-1", answer: "在" }]]);
});

test("刚说完话就被关掉，重开后接着原来那次，不重说", async () => {
  cindy.dieAfterSend = true;
  link.coming.push({ run: "r1", text: "你好" });
  await expect(machine.step()).rejects.toThrow("关掉");
  restart();
  link.coming.push({ run: "r1", text: "你好" });
  await steps(1);
  cindy.finish("r1", "在");
  await steps(1);
  expect(cindy.sessions.size).toBe(1);
  expect(cindy.sent.size).toBe(1);
  expect(link.results).toHaveLength(1);
});

test("断网时做完的，重开并连上后补交", async () => {
  link.coming.push({ run: "r1", text: "你好" });
  await steps(1);
  link.current = OFFLINE;
  cindy.finish("r1", "在");
  await steps(3);
  expect(link.results).toEqual([]);
  restart();
  link.current = ONLINE;
  link.delivery = { kind: "later" };
  await steps(2);
  expect(link.results).toEqual([]);
  link.delivery = { kind: "taken" };
  await steps(1);
  expect(link.results).toHaveLength(1);
});

test("一下来一千件，全都马上开，不用等也不退", async () => {
  const runs = Array.from({ length: 1_000 }, (_, index) => `run-${String(index).padStart(12, "0")}`);
  link.coming.push(...runs.map((run) => ({ run, text: "做", delivers: true })));
  await steps(1);
  expect(cindy.sent.size).toBe(1_000);
  expect(link.results).toEqual([]);
});

test("Server 不认的结果只交一次，不会一直重试", async () => {
  link.coming.push({ run: "r1", text: "你好" });
  await steps(1);
  cindy.finish("r1", "在");
  link.delivery = { kind: "refused", reason: "不认" };
  await steps(3);
  expect(link.results).toHaveLength(1);
});

test("Cindy 正忙就再试，试太久才放弃", async () => {
  const busy = () => new CindyError("TASK_BUSY", "正忙", true);
  cindy.troubles.push(busy(), busy());
  link.coming.push({ run: "r1", text: "你好" });
  await steps(3);
  expect(cindy.sent.size).toBe(1);

  link.coming.push({ run: "r2", text: "你好" });
  cindy.troubles.push(busy());
  await steps(1);
  now = 11 * 60_000;
  cindy.troubles.push(busy());
  await steps(1);
  expect(link.results).toEqual([["r2", { kind: "failed", reason: "正忙" }]]);
});

test("不允许做的事马上说明原因", async () => {
  cindy.troubles.push(new CindyError("PERMISSION_DENIED", "没有获得允许", false));
  link.coming.push({ run: "r1", text: "你好" });
  await steps(2);
  expect(link.results).toEqual([["r1", { kind: "failed", reason: "没有获得允许" }]]);
});

test("要接的会话被删了，就说找不到", async () => {
  link.coming.push({ run: "r1", session: "s-9", text: "你好" });
  await steps(1);
  expect(link.results).toEqual([["r1", { kind: "failed", reason: "没有这个会话" }]]);
});

test("会话出错或被停掉，也要交回去", async () => {
  link.coming.push({ run: "r1", text: "你好" });
  await steps(1);
  cindy.finish("r1", { kind: "failed", reason: "有人在 Cindy 里停掉了它" });
  await steps(1);
  expect(link.results).toEqual([
    ["r1", { kind: "failed", session: "s-1", reason: "有人在 Cindy 里停掉了它" }],
  ]);
});

test("会话的设置中途变了，用新的设置再说一次", async () => {
  cindy.sessions.set("s-7", { id: "s-7", revision: 1 });
  cindy.saved = { runs: { r1: { kind: "opened", session: "s-7", revision: 1 } } };
  cindy.sessions.set("s-7", { id: "s-7", revision: 2 });
  link.coming.push({ run: "r1", session: "s-7", text: "你好" });
  await steps(1);
  expect(cindy.sent.size).toBe(1);
});

test("一件活出了问题，不耽误后面的", async () => {
  cindy.saved = { runs: { r1: { kind: "opened", session: "s-9", revision: 1 } } };
  link.coming.push({ run: "r1", session: "s-9", text: "你好" }, { run: "r2", text: "你好" });
  await steps(1);
  expect(cindy.sent.has("host-r2")).toBe(true);
  expect(link.results).toEqual([["r1", { kind: "failed", session: "s-9", reason: "没有这个会话" }]]);
});

test("回答太长就截短，并且说明", async () => {
  link.coming.push({ run: "r1", text: "你好" });
  await steps(1);
  cindy.finish("r1", '很长的"回答"\n'.repeat(1_000));
  await steps(1);
  const [, result] = link.results[0] ?? [];
  if (result?.kind !== "answered") throw new Error("应该有回答");
  expect(new TextEncoder().encode(JSON.stringify(result.answer)).length).toBeLessThanOrEqual(1_000);
  expect(result.answer).toContain("太长了");
});

test("本机记录坏了，当作没有，不会卡住", async () => {
  cindy.saved = { runs: { r1: { kind: "odd" } } };
  link.coming.push({ run: "r2", text: "你好" });
  await steps(1);
  expect(cindy.sent.size).toBe(1);
});

test("要交文件的活，把做法一起告诉会话", async () => {
  link.coming.push({ run: "r1", text: "做一盏灯", expects: ["image", "model"] });
  await steps(1);
  const text = cindy.sent.get("host-r1")?.text ?? "";
  expect(text.startsWith("做一盏灯\n")).toBe(true);
  for (const part of ["图片、模型", "hand_in", "run 填 r1"]) expect(text).toContain(part);
});

test("没交齐就在同一个会话里催，补上了才算完", async () => {
  link.coming.push({ run: "r1", text: "做一盏灯", expects: ["image"] });
  await steps(1);
  cindy.finish("r1", "好了");
  link.delivery = { kind: "incomplete", reason: "还没交齐，缺：图片" };
  await steps(1);
  expect(cindy.sent.get("host-r1-remind-1")).toMatchObject({ session: "s-1" });
  expect(cindy.sent.get("host-r1-remind-1")?.text).toContain("缺：图片");
  await steps(2);
  expect(cindy.sent.size).toBe(2);
  restart();
  cindy.finish("r1-remind-1", "补上了");
  link.delivery = { kind: "taken" };
  await steps(1);
  expect(link.results).toEqual([["r1", { kind: "answered", session: "s-1", answer: "补上了" }]]);
  expect(cindy.sessions.size).toBe(1);
});

test("催两次还没交齐，就如实说没做成", async () => {
  link.coming.push({ run: "r1", text: "做一盏灯", expects: ["image"] });
  link.delivery = { kind: "incomplete", reason: "还没交齐，缺：图片" };
  await steps(1);
  for (const run of ["r1", "r1-remind-1", "r1-remind-2"]) {
    cindy.finish(run, "好了");
    await steps(1);
  }
  expect(cindy.sent.size).toBe(3);
  const reason = "催了 2 次，还没交齐，缺：图片";
  expect(link.results).toEqual([["r1", { kind: "failed", session: "s-1", reason }]]);
});

test("要交结论的活，光回答不算，交了才忘掉", async () => {
  link.coming.push({ run: "r1", text: "做一盏灯", delivers: true });
  await steps(1);
  const text = cindy.sent.get("host-r1")?.text ?? "";
  for (const part of ["deliver", "run 填 r1", "untested", "get_files", "save_dir", "不算改了仓库"])
    expect(text).toContain(part);
  expect(link.attached).toEqual(["r1 s-1"]);
  cindy.finish("r1", "开了协同，正在等它");
  await steps(3);
  expect(link.results).toEqual([]);
  expect(cindy.sent.size).toBe(1);
  machine.settled("r1");
  await steps(1);
  expect(cindy.saved).toEqual({ runs: {} });
  expect(link.results).toEqual([]);
});

test("安静太久就催，说还在做就重新计时，催两次没用才算做不了", async () => {
  link.coming.push({ run: "r1", text: "做一盏灯", delivers: true });
  await steps(1);
  const nudges = (): readonly string[] =>
    [...cindy.sent.keys()].filter((key) => key.includes("remind")).map((key) => key.replace("host-", ""));
  const quiet = async (run: string): Promise<void> => {
    cindy.finish(run, "在等");
    await steps(1);
    now += 10 * 60_000;
    await steps(1);
  };
  await quiet("r1");
  expect(nudges()).toHaveLength(1);
  expect(cindy.sent.get(`host-${nudges()[0] ?? ""}`)?.text).toContain("not_yet");
  machine.alive("r1");
  await quiet(nudges().at(-1) ?? "");
  await quiet(nudges().at(-1) ?? "");
  expect(nudges()).toHaveLength(3);
  expect(link.results).toEqual([]);
  await quiet(nudges().at(-1) ?? "");
  expect(link.results).toEqual([
    ["r1", { kind: "failed", session: "s-1", reason: "催了 2 次，还是没有交结论" }],
  ]);
});

test("工厂说不用做了，或者重连后不在单子上的，就不再管", async () => {
  link.coming.push({ run: "r1", text: "一", delivers: true }, { run: "r2", text: "二", delivers: true });
  await steps(1);
  link.dropped.push("r1");
  await steps(1);
  expect(await cindy.getRun("host-r1")).toMatchObject({ kind: "failed", reason: "停手了" });
  expect(await cindy.getRun("host-r2")).toEqual({ kind: "working" });
  expect(JSON.stringify(cindy.saved)).toContain("r2");
  expect(JSON.stringify(cindy.saved)).not.toContain("r1");
  link.open = [];
  await steps(1);
  expect(cindy.saved).toEqual({ runs: {} });
});

test("已经交了结论的，不打断它收尾", async () => {
  link.coming.push({ run: "r1", text: "一", delivers: true });
  await steps(1);
  link.next = () => {
    machine.settled("r1");
    return Promise.resolve({
      works: [],
      dropped: [],
      looks: [],
      replies: [],
      remarks: [],
      tidies: [],
      open: [],
    });
  };
  await steps(1);
  expect(await cindy.getRun("host-r1")).toEqual({ kind: "working" });
  expect(cindy.saved).toEqual({ runs: {} });
});

test("让会话停手时它已经不在了，也照样放下", async () => {
  link.coming.push({ run: "r1", text: "一", delivers: true });
  await steps(1);
  link.dropped.push("r1");
  cindy.troubles.push(new CindyError("TASK_NOT_FOUND", "会话被删了", false));
  await steps(1);
  expect(cindy.saved).toEqual({ runs: {} });
});

test("没能让会话停手就说出来，同时来的新活不会丢", async () => {
  link.coming.push({ run: "r1", text: "一", delivers: true });
  await steps(1);
  link.dropped.push("r1");
  link.coming.push({ run: "r2", text: "二", delivers: true });
  cindy.troubles.push(new CindyError("PERMISSION_DENIED", "不允许", false));
  await expect(machine.step()).rejects.toThrow("不允许");
  await steps(1);
  expect(JSON.stringify(cindy.saved)).toContain("r2");
  expect(JSON.stringify(cindy.saved)).not.toContain("r1");
});

test("没告诉工厂是哪个会话之前，不开始说话", async () => {
  link.canAttach = false;
  link.coming.push({ run: "r1", text: "做一盏灯", delivers: true });
  await steps(2);
  expect(cindy.sent.size).toBe(0);
  link.canAttach = true;
  await steps(1);
  expect(cindy.sent.size).toBe(1);
  expect(cindy.sessions.size).toBe(1);
});

test("新会话用指定的模型开，接着做时换成这一步的模型", async () => {
  cindy.shelves.set(undefined, open([entry(), entry({ id: "coast-2", name: "Coast 2" })]));
  link.coming.push({ run: "r1", text: "做", delivers: true, model: model() });
  await steps(1);
  expect(cindy.runtimes.get("s-1")).toMatchObject({ engine: "codex", model: "coast-3" });
  expect(await machine.inspect("r1", "s-1")).toEqual({ ok: true, used: "Coast 3" });
  link.dropped.push("r1");
  link.coming.push({
    run: "r2",
    text: "查",
    session: "s-1",
    delivers: true,
    model: model({ model: "coast-2" }),
  });
  await steps(1);
  expect(cindy.sent.get("host-r2")).toMatchObject({ session: "s-1", revision: 2 });
  expect(cindy.runtimes.get("s-1")?.model).toBe("coast-2");
  link.dropped.push("r2");
  link.coming.push({ run: "r3", text: "没选模型", session: "s-1", delivers: true });
  await steps(1);
  expect(cindy.runtimes.get("s-1")?.model).toBe("coast-2");
  expect(await machine.inspect("r3", "s-1")).toEqual({ ok: true, used: "Coast 2" });
});

test("机器上没有指定的模型，就说清楚原因退回去，不开会话也不换别的", async () => {
  const [shared, group] = [
    { device: "share:1", source: "小林分享" },
    { group: "g-1", source: "省着用" },
  ];
  cindy.shelves.set(undefined, open([entry({ speeds: ["on"] })], { groups: [{ id: "g-2", name: "别的" }] }));
  const cases = [
    [model({ model: "coast-9" }), "「Coast」里没有这个模型"],
    [model({ engine: "pi" }), "「Coast」里没有这个模型"],
    [model({ effort: "max" }), "它不支持「max」这一档"],
    [model({ fast: "ultra" }), "它不支持 Fast"],
    [model(shared), "看不到「小林分享」：不在线"],
    [model(group), "没有这条智能路由"],
  ] as const;
  for (const [index, [wanted]] of cases.entries())
    link.coming.push({ run: `r${index}`, text: "做", delivers: true, model: wanted });
  await steps(1);
  expect(link.results).toEqual(cases.map(([, reason], index) => [`r${index}`, { kind: "unfit", reason }]));
  expect([cindy.sessions.size, cindy.sent.size]).toEqual([0, 0]);
  cindy.troubles.push(new CindyError("ROUTE_UNAVAILABLE", "开会话失败：来源不可用", false));
  link.coming.push({ run: "r9", text: "做", delivers: true, model: model({ fast: "on" }) });
  await steps(1);
  expect(link.results.at(-1)).toEqual(["r9", { kind: "unfit", reason: "开会话失败：来源不可用" }]);
});

test("协同会话用错了模型就不收，用对了才记下来", async () => {
  cindy.shelves.set("share:1", open([entry()]));
  const wanted = model({ device: "share:1" });
  link.coming.push({ run: "r1", text: "查", delivers: true, team: true, model: wanted });
  await steps(1);
  expect(cindy.runtimes.has("s-1")).toBe(false);
  expect(await machine.inspect("r1", "w-1")).toMatchObject({ ok: false });
  const worker = (used: string) => ({
    session: "w-1",
    runtime: { engine: "codex", provider: "coast", model: used } as const,
    broken: false,
  });
  cindy.team = [worker("coast-2")];
  const refused = await machine.inspect("r1", "w-1");
  expect(refused).toMatchObject({ ok: false });
  expect(JSON.stringify(refused)).toContain("指定用「Coast 3」，你用的是「coast-2」");
  cindy.team = [worker("coast-3")];
  expect(await machine.inspect("r1", "w-1")).toEqual({ ok: true, used: "Coast 3" });
  expect(await machine.inspect("r1", "s-1")).toEqual({ ok: true, used: "usual" });
  cindy.troubles.push(new CindyError("HOST_NOT_READY", "正在启动", true));
  expect(await machine.inspect("r1", "w-1")).toMatchObject({ ok: false });
  expect(await machine.inspect("别的活", "w-1")).toEqual({ ok: true });
});

test("协同会话都出错停下了，一分钟后就交回去，不干等", async () => {
  link.coming.push({ run: "r1", text: "查", delivers: true, team: true });
  await steps(1);
  cindy.finish("r1", "已转交");
  const runtime = { engine: "pi", provider: "team", model: "usual" } as const;
  cindy.team = [{ session: "w-1", runtime, broken: true }];
  await steps(1);
  now = 59_000;
  await steps(1);
  expect(link.results).toEqual([]);
  now = 60_000;
  cindy.team = [...cindy.team, { session: "w-2", runtime, broken: false }];
  await steps(1);
  expect(link.results).toEqual([]);
  cindy.team = cindy.team.slice(0, 1);
  await steps(1);
  expect(link.results).toMatchObject([["r1", { kind: "failed", session: "s-1" }]]);
});

test("工厂要看模型，就把这台、别的电脑和别人分享的都交上去", async () => {
  const locations = [
    { device: "device-1", name: "画室" },
    { device: "device-2", name: "客厅" },
    { device: "share:1", name: "小林分享" },
  ];
  cindy.shelves.set(undefined, open([entry({ effortNames: { low: "省" } })], { locations }));
  cindy.shelves.set("device-1", open([]));
  cindy.shelves.set("share:1", open([entry({ engine: "acp", engineName: "Boat", speeds: ["on"] })]));
  const favorite = { provider: "coast", model: "coast-3", engine: "codex", fast: "off" } as const;
  cindy.liked = { favorites: [favorite, { ...favorite, model: "早没了" }], recents: [favorite] };
  link.looks.push("look-1");
  await steps(1);
  await expect.poll(() => link.shown.length).toBe(1);
  const [look, catalog] = link.shown[0] ?? [];
  expect(look).toBe("look-1");
  expect(
    catalog?.places.map(({ kind, name, problem, models }) => [kind, name, problem, models.length]),
  ).toEqual([
    ["own", "这台电脑", undefined, 1],
    ["computer", "画室", undefined, 0],
    ["computer", "客厅", "不在线", 0],
    ["share", "小林分享", undefined, 1],
  ]);
  expect(catalog?.places[0]?.models[0]).toMatchObject({
    engine_name: "Codex",
    efforts: [
      { id: "low", name: "省" },
      { id: "high", name: "high" },
    ],
  });
  expect(catalog?.places[3]?.models[0]).toMatchObject({ engine_name: "Boat", speeds: ["on"] });
  expect([catalog?.favorites, catalog?.recents]).toEqual([[favorite], [favorite]]);
});

test("模型太多时只去掉说明和藏起来的，不会发不出去", async () => {
  const many = Array.from({ length: 1_500 }, (_, index) =>
    entry({ id: `m-${index}`, about: "说明".repeat(30), shown: index < 600 }),
  );
  cindy.shelves.set(undefined, open(many));
  link.looks.push("look-1");
  await steps(1);
  await expect.poll(() => link.shown.length).toBe(1);
  const catalog = link.shown[0]?.[1];
  expect(catalog?.places[0]?.models).toHaveLength(600);
  expect(new TextEncoder().encode(JSON.stringify(catalog)).length).toBeLessThan(256 * 1024);
});

const REPO = { id: "someone/game", url: "https://a3-118.example.com/git/k1/game.git", name: "game" };
const TOOL = { id: "someone/tool", url: "https://a3-118.example.com/git/k1/tool.git", name: "tool" };
const breathe = (): Promise<void> => new Promise((done) => setTimeout(done, 0));

test("连上以后自己拉项目，好了才说好了，重开不重复拉", async () => {
  link.repos = [REPO];
  await steps(1);
  expect(link.states).toEqual([{ kind: "preparing" }]);
  await breathe();
  await steps(1);
  expect(link.states.at(-1)).toEqual({ kind: "ready" });
  expect(cindy.saved).toEqual({
    runs: {},
    homes: { [REPO.id]: { url: REPO.url, project: "/projects/game-factory-1" } },
  });
  link.coming.push({ run: "r1", text: "做", delivers: true, branch: "a3-118/12" });
  await steps(1);
  expect(cindy.places.get("s-1")).toEqual({ project: "/projects/game-factory-1", branch: "a3-118/12" });
  expect(cindy.saved).toMatchObject({ homes: { [REPO.id]: { url: REPO.url } } });
  link.repos = [REPO];
  await steps(1);
  expect(link.states.at(-1)).toEqual({ kind: "ready" });
  restart();
  link.repos = [REPO];
  await steps(1);
  await breathe();
  await steps(1);
  expect(link.states.at(-1)).toEqual({ kind: "ready" });
  expect(cindy.cloned).toEqual([REPO.url]);
});

test("拉不下来就说清楚，隔一会儿再试，越隔越久", async () => {
  const offline = new CindyError("REFUSED", "拉项目失败：连不上", true);
  cindy.cloneTroubles.push(offline, offline);
  link.repos = [REPO];
  const waits = [0, 5_000, 10_000];
  for (const wait of waits.slice(0, 2)) {
    now += wait;
    await steps(1);
    await breathe();
    await steps(1);
    expect(link.states.at(-1)).toEqual({ kind: "broken", reason: "拉项目失败：连不上" });
    now += 4_999 * (wait === 0 ? 1 : 2);
    await steps(1);
    await breathe();
    await steps(1);
    now -= 4_999 * (wait === 0 ? 1 : 2);
  }
  expect(cindy.cloned).toEqual([]);
  now += 10_000;
  await steps(1);
  await breathe();
  await steps(1);
  expect(link.states.at(-1)).toEqual({ kind: "ready" });
});

test("换了接入码就换一份项目，旧的从侧边栏移走；项目被删了就重新拉", async () => {
  const settle = async (): Promise<void> => {
    await steps(1);
    await breathe();
    await steps(1);
  };
  link.repos = [REPO];
  await settle();
  const fresh = { ...REPO, url: REPO.url.replace("k1", "k2") };
  link.repos = [fresh];
  await settle();
  expect([...cindy.projects.values()]).toEqual([fresh.url]);
  expect(cindy.saved).toMatchObject({ homes: { [REPO.id]: { url: fresh.url } } });
  cindy.projects.clear();
  restart();
  link.repos = [fresh];
  await settle();
  expect(cindy.cloned).toEqual([REPO.url, fresh.url, fresh.url]);
  expect(link.states.at(-1)).toEqual({ kind: "ready" });
});

test("几个项目各拉各的，活开在自己的项目里，不再用的移走", async () => {
  const settle = async (): Promise<void> => {
    for (let count = 0; count < 3; count += 1) {
      await steps(1);
      await breathe();
    }
  };
  cindy.cloneTroubles.push(new CindyError("REFUSED", "拉项目失败：连不上", true));
  link.repos = [REPO, TOOL];
  await settle();
  expect(link.prepares.at(-1)?.[1].kind).toBe("ready");
  const last = new Map(link.prepares);
  expect([...last.values()].map(({ kind }) => kind).toSorted()).toEqual(["broken", "ready"]);
  now += 60_000;
  await settle();
  expect([...new Map(link.prepares).values()]).toEqual([{ kind: "ready" }, { kind: "ready" }]);
  const branch = "a3-118/12";
  link.coming.push(
    { run: "r1", text: "做", delivers: true, branch, repo: TOOL.id },
    { run: "r2", text: "做", delivers: true, branch, repo: REPO.id },
  );
  await steps(1);
  const [tool, game] = [cindy.places.get("s-1")?.project, cindy.places.get("s-2")?.project];
  expect([tool?.includes("tool-factory"), game?.includes("game-factory")]).toEqual([true, true]);
  link.repos = [TOOL];
  await settle();
  expect([...cindy.projects.values()]).toEqual([TOOL.url]);
  const home = { url: TOOL.url, project: tool };
  expect(cindy.saved).toMatchObject({ homes: { [TOOL.id]: home } });
  expect(JSON.stringify(cindy.saved)).not.toContain(REPO.url);
});

test("准备用的会话从主线开，名字看得出是准备哪个项目", async () => {
  link.repos = [REPO];
  await steps(1);
  await breathe();
  await steps(1);
  link.coming.push({ run: "r1", text: "装好", delivers: true, branch: "HEAD", repo: REPO.id });
  await steps(1);
  expect(cindy.places.get("s-1")).toMatchObject({ branch: "HEAD" });
  expect(cindy.titles.get("s-1")).toBe("工厂准备 game");
});

test("更新插件以后，原来那份项目接着用，不重新拉", async () => {
  const project = "/projects/game-factory-9";
  cindy.projects.set(project, REPO.url);
  cindy.saved = { runs: {}, home: { url: REPO.url, project } };
  restart();
  link.repos = [REPO];
  await steps(1);
  await breathe();
  await steps(1);
  expect(link.states.at(-1)).toEqual({ kind: "ready" });
  expect([cindy.cloned, [...cindy.projects.keys()]]).toEqual([[], [project]]);
  expect(cindy.saved).toEqual({ runs: {}, homes: { [REPO.id]: { url: REPO.url, project } } });
});

test("项目还没准备好就来的活，等好了再开会话", async () => {
  cindy.cloneTroubles.push(new CindyError("REFUSED", "拉项目失败：连不上", true));
  link.repos = [REPO];
  link.coming.push({ run: "r1", text: "做", delivers: true, branch: "a3-118/12", repo: REPO.id });
  await steps(1);
  await breathe();
  await steps(1);
  expect([cindy.places.size, link.results]).toEqual([0, []]);
  now += 6_000;
  await steps(1);
  await breathe();
  await steps(1);
  expect(cindy.places.get("s-1")).toEqual({ project: "/projects/game-factory-1", branch: "a3-118/12" });
});

test("会话或者协同弹出卡片，就告诉工厂在等人，一直等到有人点", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true });
  await steps(1);
  const later = async (ms: number): Promise<void> => {
    now += ms;
    await steps(1);
  };
  await later(10_000);
  expect(link.prompts).toEqual([["r1", undefined]]);

  const approval: Prompt = { what: "approval", session: "s-1", app: "cindy" };
  cindy.held = approval;
  link.canTell = false;
  await later(10_000);
  link.canTell = true;
  await later(1_000);
  expect(link.prompts.at(-1)).toEqual(["r1", approval]);
  cindy.finish("r1", "做完了，忘了交");
  for (let count = 0; count < 200; count += 1) await later(60_000);
  expect(link.results).toEqual([]);
  expect(link.prompts).toHaveLength(2);
  expect([...cindy.sent.keys()].filter((key) => key.includes("remind"))).toEqual([]);

  cindy.blind = true;
  await later(10_000);
  expect(link.prompts).toHaveLength(2);
  cindy.blind = false;
  cindy.held = undefined;
  await later(10_000);
  expect(link.prompts.at(-1)).toEqual(["r1", undefined]);
  expect([...cindy.sent.keys()].at(-1)).toContain("r1-call-1");
  cindy.finish("r1-call-1", "做完了，又忘了交");
  await later(1_000);
  await later(1_000);
  expect([...cindy.sent.keys()].at(-1)).toContain("r1-call-1");
  await later(10 * 60_000);
  await later(10 * 60_000);
  await later(10 * 60_000);
  expect([...cindy.sent.keys()].some((key) => key.includes("remind"))).toBe(true);
});

test("问了下单的人就一直等，答案来了发回原来的会话，只发一次", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true });
  await steps(1);
  expect(await machine.asking("r1", "s-1")).toBe(true);
  cindy.finish("r1", "在等下单的人答");
  for (let count = 0; count < 100; count += 1) {
    now += 60_000;
    await steps(1);
  }
  restart();
  now += 60 * 60_000;
  await steps(3);
  expect([...cindy.sent.keys()]).toEqual(["host-r1"]);
  expect(link.results).toEqual([]);

  const reply = { run: "r1", number: 1, by: "someone", text: "要暖光" };
  link.canHear = false;
  link.answers.push(reply);
  await steps(2);
  const sent = cindy.sent.get("host-r1-answer-1");
  expect(sent).toMatchObject({ session: "s-1" });
  expect(sent?.text).toContain("someone 答了你问的：\n\n要暖光");
  restart();
  link.canHear = true;
  link.answers.push(reply);
  await steps(2);
  expect(link.heardOf).toEqual(["r1 1"]);
  expect(cindy.sent.size).toBe(2);

  cindy.finish("r1-answer-1", "做完了，忘了交");
  await steps(1);
  now += 10 * 60_000;
  await steps(1);
  expect([...cindy.sent.keys()].at(-1)).toContain("remind");
});

test("会话还没停下来，就等它停了再把答案发过去", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true, team: true });
  await steps(1);
  expect(await machine.asking("r1", "s-worker")).toBe(false);
  link.answers.push({ run: "r1", number: 1, by: "someone", text: "要暖光" });
  await steps(3);
  expect(cindy.sent.size).toBe(1);
  expect(link.heardOf).toEqual([]);
  cindy.finish("r1", "协同在等下单的人答");
  await steps(1);
  expect(cindy.sent.get("host-r1-answer-1")?.text).toContain("一字不改转给协同会话");
  expect(link.heardOf).toEqual(["r1 1"]);
  link.answers.push({ run: "没有的", number: 1, by: "someone", text: "什么" });
  await steps(1);
  expect(link.heardOf).toHaveLength(1);
});

test("做到一半的插话马上递进正在忙的会话，只递一次，断了重连也不重复", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true });
  await steps(1);
  const said = { run: "r1", number: 3, by: "someone", text: "灯罩要蓝的" };
  link.canHear = false;
  link.said.push(said);
  await steps(2);
  expect([...cindy.steered.keys()]).toEqual(["r1-remark-3"]);
  expect(cindy.steered.get("r1-remark-3")).toMatchObject({ session: "s-1" });
  expect(cindy.steered.get("r1-remark-3")?.text).toContain("下单的人刚说：\n\n灯罩要蓝的");
  cindy.steered.clear();
  restart();
  link.canHear = true;
  link.said.push(said);
  await steps(2);
  expect(cindy.steered.size).toBe(0);
  expect(link.nudges).toEqual(["r1 3"]);
  expect([...cindy.sent.keys()]).toEqual(["host-r1"]);
  link.said.push({ ...said, number: 4, text: "再高一点" }, { ...said, number: 5, text: "算了" });
  await steps(1);
  expect([...cindy.steered.keys()]).toEqual(["r1-remark-4", "r1-remark-5"]);
});

test("任务单还没轮到就先不插话，免得跑在任务单前面", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true });
  await steps(1);
  cindy.finish("r1", { kind: "working", queued: true });
  link.said.push({ run: "r1", number: 1, by: "someone", text: "灯罩要蓝的" });
  await steps(3);
  expect([cindy.steered.size, cindy.sent.size, link.nudges.length]).toEqual([0, 1, 0]);
  cindy.finish("r1", { kind: "working" });
  await steps(1);
  expect([cindy.steered.size, link.nudges]).toEqual([1, ["r1 1"]]);
});

test("会话停着没交，插话就当新的一句发过去，等它做完再催", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true });
  await steps(1);
  cindy.finish("r1", "做好了，忘了交");
  link.said.push({ run: "r1", number: 1, by: "someone", text: "灯罩要蓝的" });
  await steps(1);
  expect(cindy.steered.size).toBe(0);
  expect(cindy.sent.get("host-r1-remark-1")).toMatchObject({ session: "s-1" });
  expect(link.nudges).toEqual(["r1 1"]);
  now += 60 * 60_000;
  await steps(2);
  expect([...cindy.sent.keys()].some((key) => key.includes("remind"))).toBe(false);
});

test("递不进去就先放着，再也递不进去就算了，交结果时工厂还会拦一次", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true });
  await steps(1);
  const said = { run: "r1", number: 1, by: "someone", text: "灯罩要蓝的" };
  const steer = cindy.steer;
  const broken = (retryable: boolean) => () => Promise.reject(new CindyError("BUSY", "忙", retryable));
  Object.assign(cindy, { steer: broken(true) });
  link.said.push(said);
  await steps(2);
  expect(link.nudges).toEqual([]);
  Object.assign(cindy, { steer });
  await steps(1);
  expect([cindy.steered.size, link.nudges]).toEqual([1, ["r1 1"]]);
  Object.assign(cindy, { steer: broken(false) });
  link.said.push({ ...said, number: 2 });
  await steps(2);
  expect(link.nudges).toEqual(["r1 1", "r1 2"]);
  link.said.push({ ...said, run: "没有的", number: 9 });
  await steps(2);
  expect(link.nudges).toHaveLength(2);
  expect(link.results).toEqual([]);
});

test("单子合并了就把会话归档，正忙就过会儿再来，早就不在了也算清好", async () => {
  link.toTidy.push(
    { run: "r1", session: "s-1" },
    { run: "r2", session: "s-2" },
    { run: "r3", session: "s-3" },
  );
  cindy.archiveTroubles.push(
    new CindyError("TASK_BUSY", "正忙", true),
    new CindyError("TASK_NOT_FOUND", "没有这个会话", false),
  );
  await steps(3);
  expect(cindy.archived).toEqual(["s-3"]);
  expect(link.tidiedRuns).toEqual(["r2", "r3"]);
  now += 60_000;
  link.canHear = false;
  await steps(1);
  expect(cindy.archived).toEqual(["s-3", "s-1"]);
  now += 60_000;
  link.canHear = true;
  await steps(2);
  expect(link.tidiedRuns).toEqual(["r2", "r3", "r1"]);
  now += 600_000;
  await steps(2);
  expect(cindy.archived).toEqual(["s-3", "s-1", "s-1"]);
});

test("有卡片在等人时不让交做不了，卡片没了再提醒一次，之后才让交", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true });
  await steps(1);
  expect(await machine.wait("r1")).toBe("nobody");
  expect(await machine.wait("没有的")).toBe("nobody");
  cindy.held = { what: "approval", session: "s-1", app: "cindy" };
  expect(await machine.wait("r1")).toBe("still");
  expect(await machine.wait("r1")).toBe("still");
  cindy.held = undefined;
  expect(await machine.wait("r1")).toBe("gone");
  expect(await machine.wait("r1")).toBe("nobody");
});

test("没等到人就收工的会话，叫它把卡片重新弹出来，叫很多次才停", async () => {
  link.coming.push({ run: "r1", text: "做", delivers: true });
  await steps(1);
  const approval: Prompt = { what: "approval", session: "s-1", app: "cindy" };
  for (let calls = 1; calls <= 21; calls += 1) {
    cindy.held = approval;
    now += 10_000;
    await steps(1);
    cindy.held = undefined;
    cindy.finish(calls === 1 ? "r1" : `r1-call-${calls - 1}`, "命令没返回，先停下了");
    now += 10_000;
    await steps(1);
  }
  const called = [...cindy.sent.keys()].filter((key) => key.includes("-call-"));
  expect(called).toHaveLength(20);
  expect(cindy.sent.get("host-r1-call-1")?.text).toContain("再跑一次");
  expect(link.results).toMatchObject([["r1", { kind: "failed", session: "s-1" }]]);
  expect(JSON.stringify(link.results)).toContain("没有人点");
});

test("接着做的会话还在忙就等一等，一直忙就换一个新的", async () => {
  const known = await cindy.createSession("旧的", "工厂 #12");
  cindy.busy = true;
  link.coming.push({ run: "r2", text: "接着做", session: known.id, delivers: true });
  await steps(1);
  now += 4 * 60_000;
  await steps(1);
  expect(link.attached).toEqual([]);
  now += 60_000;
  await steps(1);
  expect(link.attached).toHaveLength(1);
  expect(link.attached[0]).not.toContain(known.id);

  cindy.busy = false;
  link.coming.push({ run: "r3", text: "接着做", session: known.id, delivers: true });
  await steps(1);
  expect(link.attached.at(-1)).toBe(`r3 ${known.id}`);
});

test("协同的活：主会话只收到怎么安排，任务单由协同会话自己取", async () => {
  const sheet = "# 任务单\n\n画一盏灯";
  const work = { run: "r1", text: `怎么安排\n\n${sheet}`, sheet, delivers: true, team: true } as const;
  link.coming.push(work);
  await steps(1);
  const told = [...cindy.sent.values()].map((sent) => sent.text).join("\n");
  expect(told).toContain("怎么安排");
  expect(told).toContain("get_task，run 填 r1");
  expect(told).not.toContain("画一盏灯");
  const taken = await machine.sheet("r1", "w-1");
  expect(taken).toMatchObject({ ok: true });
  expect(JSON.stringify(taken)).toContain("画一盏灯");
  expect(JSON.stringify(taken)).toContain("怎么交结论");
  expect(await machine.sheet("r1", "s-1")).toMatchObject({ ok: false });

  machine = createMachine({ cindy, link, nowMs: () => now });
  expect(await machine.sheet("r1", "w-1")).toMatchObject({ ok: false });
  link.coming.push(work);
  await steps(1);
  expect(await machine.sheet("r1", "w-1")).toEqual(taken);
  link.dropped.push("r1");
  await steps(1);
  expect(await machine.sheet("r1", "w-1")).toMatchObject({ ok: false });
});

test("旧的 Server 没有单独给任务单，就照原来的整份交给主会话", async () => {
  link.coming.push({ run: "r1", text: "怎么安排\n\n# 任务单\n\n画一盏灯", delivers: true, team: true });
  await steps(1);
  expect(JSON.stringify([...cindy.sent.values()])).toContain("画一盏灯");
});

test("工头看一张单，新开主线会话，名字里写着是哪张，只照材料里的格式答", async () => {
  link.repos = [REPO];
  await steps(1);
  await breathe();
  await steps(1);
  const look = { review: true, look: 12, permission: "auto", branch: "HEAD", repo: REPO.id } as const;
  link.coming.push({ run: "r1", text: "看一遍", ...look });
  await steps(1);
  expect(cindy.titles.get("s-1")).toBe("工头看 #12");
  expect(cindy.places.get("s-1")).toMatchObject({ branch: "HEAD", review: true, permission: "auto" });
  expect(cindy.sent.get("host-r1")?.text).toBe("看一遍");
  cindy.finish("r1", "结论：开工");
  await steps(2);
  expect(link.results).toEqual([["r1", { kind: "answered", session: "s-1", answer: "结论：开工" }]]);
});

test("独立评审新开主线会话，重连只能取自己的材料，直接答复报告", async () => {
  link.repos = [REPO];
  await steps(1);
  await breathe();
  await steps(1);
  link.coming.push({ run: "r1", text: "开发", branch: "a3-118/12", repo: REPO.id });
  await steps(1);
  cindy.finish("r1", "做好");
  await steps(1);
  link.coming.push({
    run: "r2",
    text: "核对",
    session: "s-1",
    review: true,
    permission: "auto",
    branch: "HEAD",
    repo: REPO.id,
  });
  await steps(1);
  expect(cindy.places.get("s-2")).toMatchObject({ branch: "HEAD", review: true, permission: "auto" });
  expect(cindy.titles.get("s-2")).toBe("工厂独立评审 game");
  expect(cindy.sent.get("host-r2")?.text).toContain("直接回复完整报告");
  restart();
  expect(await machine.permits("s-2", "deliver", { run: "r2" })).toBe(false);
  expect(await machine.permits("s-2", "push_code", { run: "r1" })).toBe(false);
  expect(await machine.permits("s-2", "get_files", { run: "r1" })).toBe(false);
  expect(await machine.permits("s-2", "get_files", { run: "r2" })).toBe(true);
  cindy.finish("r2", "结论：待核实");
  await steps(1);
  expect(link.results.at(-1)).toEqual(["r2", { kind: "answered", session: "s-2", answer: "结论：待核实" }]);
});

test("权限只在对应项目开新会话时设置，续做不会重开或改权", async () => {
  link.repos = [REPO];
  await steps(1);
  await breathe();
  await steps(1);
  const place = { branch: "a3-118/12", repo: REPO.id };
  link.coming.push({ ...place, run: "r1", text: "开发", permission: "ask" });
  await steps(1);
  const original = { project: "/projects/game-factory-1", branch: place.branch, permission: "ask" };
  expect(cindy.places.get("s-1")).toEqual(original);
  cindy.finish("r1", "做好");
  await steps(1);
  link.coming.push({ ...place, run: "r2", text: "继续", session: "s-1", permission: "bypassPermissions" });
  await steps(1);
  expect(cindy.sessions.size).toBe(1);
  expect(cindy.places.get("s-1")).toEqual(original);
  expect(cindy.sent.get("host-r2")?.session).toBe("s-1");
});

test("没指明项目时不在默认目录开完全访问会话", async () => {
  link.coming.push({ run: "r1", text: "开发", permission: "bypassPermissions" });
  await steps(1);
  expect(cindy.sessions.size).toBe(0);
  expect(link.results.at(-1)).toMatchObject(["r1", { kind: "failed" }]);
});

test("实际接单的机器不支持所选模型的权限时，不开会话或改用别的权限", async () => {
  cindy.shelves.set(undefined, open([entry({ permissions: ["ask"] })]));
  link.coming.push({
    run: "r1",
    text: "核对",
    model: model(),
    permission: "bypassPermissions",
    review: true,
  });
  await steps(1);
  expect(link.results).toEqual([["r1", { kind: "unfit", reason: "当前引擎和这台机器无法使用所选会话权限" }]]);
  expect(cindy.sessions.size).toBe(0);
});
