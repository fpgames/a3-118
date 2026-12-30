import { beforeEach, expect, test } from "vitest";
import { CindyError } from "../src/cindy/cindy.ts";
import type { RunResult, Work } from "../src/generated/protocol.ts";
import type { Delivery, Heard, Link, LinkState } from "../src/link/link.ts";
import { createMachine, type Machine } from "../src/roles/machine.ts";
import { FakeCindy } from "./fake-cindy.ts";

const ONLINE: LinkState = { kind: "online", server: "a3-118.example.com", machine: "mac" };
const OFFLINE: LinkState = { kind: "offline", server: "a3-118.example.com", reason: "断网" };

type Loose = Omit<Work, "delivers" | "team"> & Partial<Work>;

class FakeLink implements Link {
  readonly coming: Loose[] = [];
  readonly attached: string[] = [];
  readonly dropped: string[] = [];
  open: readonly string[] | undefined;
  canAttach = true;
  readonly results: [string, RunResult][] = [];
  readonly waits: number[] = [];
  current = ONLINE;
  delivery: Delivery = { kind: "taken" };

  readonly state = (): LinkState => this.current;
  readonly answerLimitBytes = (): number => 1_000;
  next = (waitMs: number): Promise<Heard> => {
    this.waits.push(waitMs);
    const works = this.coming.splice(0).map((work) => ({ delivers: false, team: false, ...work }));
    const heard = { works, dropped: this.dropped.splice(0) };
    const open = this.open;
    this.open = undefined;
    return Promise.resolve(open === undefined ? heard : { ...heard, open });
  };
  readonly attach = (run: string, session: string): Promise<boolean> => {
    if (this.canAttach) this.attached.push(`${run} ${session}`);
    return Promise.resolve(this.canAttach);
  };
  readonly submit = (run: string, result: RunResult): Promise<Delivery> => {
    if (this.delivery.kind === "taken" || this.delivery.kind === "refused" || result.kind === "failed")
      this.results.push([run, result]);
    const failed = result.kind === "failed" && this.delivery.kind === "incomplete";
    return Promise.resolve(failed ? { kind: "taken" } : this.delivery);
  };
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
  for (const part of ["deliver", "run 填 r1", "untested", "get_files"]) expect(text).toContain(part);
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
    return Promise.resolve({ works: [], dropped: [], open: [] });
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
