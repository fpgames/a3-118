import { expect, test } from "vitest";
import type { Code, HandedIn, Offer, RunResult, Tickets } from "../src/generated/protocol.ts";
import type { Saved } from "../src/cindy/cindy.ts";
import { AWAY, type Answer, type Delivery, type Link } from "../src/link/link.ts";
import { briefing, useTool } from "../src/roles/hand-in.ts";
import type { Inspected, Sheet, Waited } from "../src/roles/machine.ts";

const FILE: Offer = { name: "灯.glb", bytes: 3, md5: "0".repeat(32) };
const UPLOAD = {
  url: "https://files.example.com/a?x=1&y=2",
  headers: [{ name: "Content-Type", value: "model/gltf-binary" }],
};

function linkWith(offered: Answer<Tickets>, checked: Answer<HandedIn>): Link {
  const unused = () => Promise.reject(new Error("这里用不到"));
  return {
    state: () => ({ kind: "unset" }),
    ready: () => Promise.resolve(true),
    answerLimitBytes: () => 0,
    next: unused,
    submit: unused,
    offer: () => Promise.resolve(offered),
    check: () => Promise.resolve(checked),
    inputs: unused,
    attach: unused,
    show: unused,
    prompted: unused,
    question: unused,
    heard: unused,
    nudged: unused,
    tidied: unused,
    code: unused,
    prepared: unused,
  };
}

let inspected: Inspected = { ok: true };
let waited: Waited = "nobody";
let sheet: Sheet = { ok: true, text: "# 任务单" };
let pushing: (run: string, by: string, ticket: string) => Answer<Code> = () => down;
let saving = (_url: string, _ticket: string, name: string): Saved => ({ kind: "saved", name, bytes: 3 });
const settled: string[] = [];
const alive: string[] = [];
const use = (link: Link, tool: string, args: unknown, session: string | undefined = "s-1") =>
  useTool(
    {
      link,
      session,
      save: (url, ticket, name) => Promise.resolve(saving(url, ticket, name)),
      inspect: () => Promise.resolve(inspected),
      sheet: () => Promise.resolve(sheet),
      wait: () => Promise.resolve(waited),
      push: (run, by, ticket) => Promise.resolve(pushing(run, by, ticket)),
      asking: (_run, session) => Promise.resolve(session === "s-1"),
      settled: (run) => settled.push(run),
      alive: (run) => alive.push(run),
    },
    tool,
    args,
  );

const down = { ok: false, reason: "连不上" } as const;

test("不用交文件的活，什么都不多说", () => {
  expect(briefing({ run: "r1", text: "你好", delivers: false, team: false })).toBe("");
  expect(briefing({ run: "r1", text: "你好", expects: [], delivers: false, team: false })).toBe("");
});

test("报上文件，拿到能直接用的上传命令", async () => {
  const files = [
    { number: 1, name: "灯.glb", upload: UPLOAD },
    { number: 2, name: "图.png" },
  ];
  const link = linkWith({ ok: true, value: { files } }, down);
  expect(await use(link, "hand_in", { run: "r1", files: [FILE] })).toMatchObject({
    ok: true,
    result: {
      files: [
        {
          name: "灯.glb",
          upload: `curl -sS -o /dev/null -w "%{http_code}" -T "FILE" -H "Content-Type: model/gltf-binary" "${UPLOAD.url}"`,
        },
        { name: "图.png", upload: "已经交过，不用再传" },
      ],
    },
  });
});

test("核对后说清楚还差什么", async () => {
  const cases = [
    [{ absent: ["灯.glb"], missing: ["model"] }, false, "灯.glb 没有传到"],
    [{ absent: [], missing: ["video", "document"] }, false, "还缺：视频、文档"],
    [{ absent: [], missing: [] }, true, "都收到了"],
  ] as const;
  for (const [{ absent, missing }, ok, text] of cases) {
    const value = { absent: [...absent], missing: [...missing] };
    const reply = await use(linkWith(down, { ok: true, value }), "hand_in_done", { run: "r1" });
    expect(reply.ok).toBe(ok);
    expect(JSON.stringify(reply)).toContain(text);
  }
});

test("参数不对、连不上、没有这个工具，都说明原因", async () => {
  const link = linkWith(down, down);
  expect(await use(link, "hand_in", { run: "r1", files: [] })).toMatchObject({ ok: false });
  expect(await use(link, "hand_in_done", {})).toMatchObject({ ok: false });
  expect(await use(link, "hand_in", { run: "r1", files: [FILE] })).toEqual({
    ok: false,
    message: "连不上",
  });
  expect(await use(link, "hand_in_done", { run: "r1" })).toEqual({ ok: false, message: "连不上" });
  expect(await use(link, "other", {})).toMatchObject({ ok: false });
});

test("交结论：带上是哪个会话，收下了才算交完", async () => {
  const asked: [string, RunResult][] = [];
  let delivery: Delivery = { kind: "taken" };
  const link: Link = {
    ...linkWith(down, down),
    submit: (run, result) => {
      asked.push([run, result]);
      return Promise.resolve(delivery);
    },
  };
  const checks = [{ what: "亮不亮", verdict: "untested", note: "没有灯泡" }];
  const args = { run: "r1", verdict: "passed", note: "画好了", checks, session_context: { session_id: "x" } };
  expect(await use(link, "deliver", args)).toMatchObject({ ok: true });
  expect(asked).toEqual([
    ["r1", { kind: "delivered", session: "s-1", verdict: "passed", note: "画好了", checks }],
  ]);
  expect(settled).toEqual(["r1"]);
  delivery = { kind: "refused", reason: "这个节点要由协同会话来交" };
  expect(await use(link, "deliver", args)).toEqual({ ok: false, message: "这个节点要由协同会话来交" });
  delivery = { kind: "later" };
  expect(await use(link, "deliver", args)).toMatchObject({ ok: false });
  expect(settled).toEqual(["r1"]);
  inspected = { ok: false, reason: "用错了模型" };
  delivery = { kind: "taken" };
  expect(await use(link, "deliver", args)).toEqual({ ok: false, message: "用错了模型" });
  expect(asked).toHaveLength(3);
  inspected = { ok: true, used: "Coast 3" };
  const named = { ...args, title: "[功能] 灯", pull: "## 做了什么" };
  expect(await use(link, "deliver", named)).toMatchObject({ ok: true });
  expect(asked.at(-1)).toMatchObject(["r1", { used: "Coast 3", title: "[功能] 灯", pull: "## 做了什么" }]);
  const inspect = () => Promise.resolve(inspected);
  const save = () => Promise.reject(new Error("用不到"));
  const asking = () => Promise.resolve(true);
  const quiet = { asking, settled: () => undefined, alive: () => undefined };
  const wait = () => Promise.resolve("nobody" as const);
  const push = () => Promise.reject(new Error("用不到"));
  const taking = () => Promise.resolve(sheet);
  const nobody = { link, session: undefined, save, push, inspect, sheet: taking, wait, ...quiet };
  expect(await useTool(nobody, "deliver", args)).toMatchObject({ ok: false });
  expect(await useTool(nobody, "get_task", args)).toMatchObject({ ok: false });
  expect(await use(link, "deliver", { ...args, verdict: "差不多" })).toMatchObject({ ok: false });
});

test("看前面交的文件、说还没做完", async () => {
  const file = { name: "灯.png", bytes: 3, md5: "0".repeat(32), url: "https://files.example.com/a?x=1" };
  const link: Link = {
    ...linkWith(down, down),
    inputs: () => Promise.resolve({ ok: true, value: { files: [file] } }),
  };
  const blind = await use(link, "get_files", { run: "r1" });
  expect(blind).toMatchObject({ ok: false });
  expect(JSON.stringify(blind)).toContain("save_dir");

  const args = { run: "r1", save_deposit: { token: "t-1", dir_name: "in" } };
  const asked: unknown[] = [];
  saving = (url, ticket, name) => {
    asked.push([url, ticket, name]);
    return { kind: "saved", name: "灯-1.png", bytes: 3 };
  };
  const kept = { result: { files: [{ name: "灯.png", saved: "灯-1.png" }] } };
  expect(await use(link, "get_files", args)).toMatchObject(kept);
  expect(asked).toEqual([[file.url, "t-1", "灯.png"]]);

  saving = (_url, _ticket, name) => ({ kind: "saved", name, bytes: 2 });
  expect(JSON.stringify(await use(link, "get_files", args))).toContain("只存下来一部分");
  saving = () => ({ kind: "failed", reason: "票据写满了" });
  const reply = JSON.stringify(await use(link, "get_files", args));
  expect(reply).toContain("票据写满了");
  expect(reply).toContain('curl -sS -o \\"灯.png\\" \\"https://files.example.com/a?x=1\\"');
  expect(reply).toContain("require_escalated");
  expect(await use(link, "not_yet", { run: "r1" })).toMatchObject({ ok: true });
  expect(alive).toEqual(["r1"]);
});

test("命令在等人点确认时，不收做不了，别的照收", async () => {
  const sent: RunResult[] = [];
  const link: Link = {
    ...linkWith(down, down),
    submit: (_, result) => {
      sent.push(result);
      return Promise.resolve({ kind: "taken" });
    },
  };
  const deliver = (verdict: string) => use(link, "deliver", { run: "r9", verdict, note: "命令没返回" });
  waited = "still";
  expect(JSON.stringify(await deliver("blocked"))).toContain("不算做不了");
  waited = "gone";
  expect(JSON.stringify(await deliver("blocked"))).toContain("再跑一次");
  expect(sent).toEqual([]);
  expect(await deliver("rejected")).toMatchObject({ ok: true });
  waited = "nobody";
  expect(await deliver("blocked")).toMatchObject({ ok: true });
  expect(sent).toHaveLength(2);
});

test("有事要下单的人定，就交给工厂去问，问完停下来", async () => {
  const asked: unknown[] = [];
  let answer: Answer<{ receipt: "applied" }> = { ok: true, value: { receipt: "applied" } };
  const link: Link = {
    ...linkWith(down, down),
    question: (run, question) => {
      asked.push([run, question]);
      return Promise.resolve(answer);
    },
  };
  const args = { run: "r1", question: "暖光还是冷光", choices: [{ label: "暖光", about: "像傍晚" }] };
  expect(JSON.stringify(await use(link, "ask_orderer", args))).toContain("结束这一轮");
  expect(JSON.stringify(await use(link, "ask_orderer", args, "s-2"))).toContain("回报主会话");
  expect(await use(link, "ask_orderer", { run: "r1", question: "多高" })).toMatchObject({ ok: true });
  expect(asked).toEqual([
    ["r1", { question: "暖光还是冷光", choices: args.choices }],
    ["r1", { question: "暖光还是冷光", choices: args.choices }],
    ["r1", { question: "多高" }],
  ]);
  answer = { ok: false, reason: "上一个问题还没答" };
  expect(await use(link, "ask_orderer", args)).toEqual({ ok: false, message: "上一个问题还没答" });
  expect(await use(link, "ask_orderer", { run: "r1", question: "" })).toMatchObject({ ok: false });
  const work = { run: "r1", text: "做", delivers: true, team: false };
  expect(briefing({ ...work, branch: "a3-118/12" })).toContain("ask_orderer");
  expect(briefing({ ...work, branch: "HEAD" })).not.toContain("ask_orderer");
});

test("要交代码的活，说清怎么提交、怎么打包，不和文件混在一起", () => {
  const work = { run: "r1", text: "写", delivers: true, team: false } as const;
  const both = briefing({ ...work, expects: ["code", "image"] });
  for (const part of ["git bundle create out/code.bundle HEAD --not --remotes", "push_code", "不要 git push"])
    expect(both).toContain(part);
  expect(both).toContain("必须交：图片。");
  expect(both).not.toContain("--author");
  const author = { name: "writer", email: "6+writer@users.noreply.github.com" };
  const signed = briefing({ ...work, expects: ["code"], author });
  expect(signed).toContain('--author="writer <6+writer@users.noreply.github.com>"');
  expect(briefing({ ...work, expects: ["code"] })).not.toContain("必须交：");
  expect(briefing({ ...work, expects: ["image"] })).not.toContain("push_code");
});

test("把代码包交给工厂，不收就把原因原样告诉会话", async () => {
  const link = linkWith(down, down);
  const args = { run: "r1", dir_deposit: { token: "d-1", file_count: 1 } };
  const asked: unknown[] = [];
  pushing = (...about) => {
    asked.push(about);
    return { ok: true, value: { commit: "a1", commits: 2, files: 3, added: 40, removed: 5 } };
  };
  expect(JSON.stringify(await use(link, "push_code", args))).toContain(
    "2 个提交，3 个文件，加 40 行，减 5 行",
  );
  expect(asked).toEqual([["r1", "s-1", "d-1"]]);
  const page = "https://github.com/someone/game/blob/a1";
  pushing = () => ({
    ok: true,
    value: { commit: "a1", commits: 1, files: 1, added: 1, removed: 0, page },
  });
  expect(JSON.stringify(await use(link, "push_code", args))).toContain(`(${page}/图在仓库里的路径?raw=true)`);
  pushing = () => ({ ok: false, reason: "src/a.rs 第 3 行有密钥" });
  expect(await use(link, "push_code", args)).toEqual({ ok: false, message: "src/a.rs 第 3 行有密钥" });
  expect(JSON.stringify(await use(link, "push_code", { run: "r1" }))).toContain("没有收到代码包");
  expect(asked).toHaveLength(1);
});

test("连不上 Server 时什么都不交，说清楚这不算做不了", async () => {
  const link: Link = { ...linkWith(down, down), ready: () => Promise.resolve(false) };
  const run = "r1";
  const calls = [
    ["push_code", { run, dir_deposit: { token: "t" } }],
    ["deliver", { run, verdict: "blocked", note: "推不上去" }],
    ["hand_in", { run, files: [FILE] }],
    ["get_files", { run }],
  ] as const;
  for (const [tool, args] of calls) expect(await use(link, tool, args)).toEqual({ ok: false, message: AWAY });
  expect(await use(link, "not_yet", { run })).toMatchObject({ ok: true });
});

test("协同会话自己取任务单，取不到就说为什么", async () => {
  const link = linkWith(down, down);
  sheet = { ok: true, text: "# 任务单\n\n画灯" };
  expect(await use(link, "get_task", { run: "r1" })).toEqual({
    ok: true,
    result: { task: "# 任务单\n\n画灯" },
  });
  sheet = { ok: false, reason: "主会话不做" };
  expect(await use(link, "get_task", { run: "r1" })).toEqual({ ok: false, message: "主会话不做" });
  expect(await use(link, "get_task", {})).toMatchObject({ ok: false });
});
