import { expect, test } from "vitest";
import { CindyError } from "../src/cindy/cindy.ts";
import { explain, plainText, realCindy, type RawCindy, type SameOrigin } from "../src/cindy/real.ts";
import { model } from "./fake-cindy.ts";

const unused = () => Promise.reject(new Error("这条用例用不到"));

const raw = (tasks: Partial<RawCindy["tasks"]>, fetch: RawCindy["fetch"] = unused): RawCindy => ({
  fetch,
  request: unused,
  fs: unused,
  network: { read: unused, close: () => Promise.resolve({ ok: true }) },
  tasks: {
    capabilities: () => ({ createPermissionMode: true }),
    create: unused,
    get: unused,
    send: unused,
    getRun: unused,
    cancel: unused,
    readMessages: unused,
    setModel: unused,
    getTeam: unused,
    ...tasks,
  },
  targets: { send: unused, resolve: unused },
  host: { call: unused },
});

test("找回答时会往后翻页，只认最后那条的编号", async () => {
  const asked: unknown[] = [];
  const cindy = realCindy(
    raw({
      readMessages: (request) => {
        asked.push(request["after"]);
        return Promise.resolve(
          request["after"] === undefined
            ? { items: [{ id: "m1", content: "旧的" }], nextCursor: "p2" }
            : { items: [{ id: "m2", content: [{ type: "text", text: "新的" }] }], nextCursor: null },
        );
      },
    }),
    unused,
  );
  expect(await cindy.readMessage("s1", "m2")).toBe("新的");
  expect(asked).toEqual([undefined, "p2"]);
  await expect(cindy.readMessage("s1", "m3")).rejects.toThrow("找不到");
});

test("让会话停手时带着操作编号", async () => {
  const asked: unknown[] = [];
  const cancel = (request: unknown) => {
    asked.push(request);
    return Promise.resolve({ status: "stopping" });
  };
  await realCindy(raw({ cancel }), unused).cancel("h1", "r1-cancel");
  await expect(realCindy(raw({}), unused).archive("s-1")).rejects.toThrow("不能归档");
  expect(asked).toEqual([{ runId: "h1", requestKey: "r1-cancel" }]);
});

test("还没有定论的状态不当成做完", async () => {
  const state = (run: unknown) => realCindy(raw({ getRun: () => Promise.resolve(run) }), unused).getRun("h1");
  for (const status of ["queued", "running", "stopping", "reconciling"]) {
    expect(await state({ status })).toEqual({
      kind: "working",
      ...(status === "queued" ? { queued: true } : {}),
    });
  }
  expect(await state({ status: "completed", outputMessageId: "m1" })).toEqual({
    kind: "answered",
    message: "m1",
  });
  expect((await state({ status: "completed" })).kind).toBe("failed");
  expect((await state({ status: "interrupted" })).kind).toBe("failed");
  await expect(state({ status: "没见过的" })).rejects.toMatchObject({ code: "UNREADABLE" });
});

test("Cindy 的错误带着编号，分得清能不能再试", async () => {
  const failing = (error: unknown) =>
    realCindy(
      raw({
        get: () => {
          throw error;
        },
      }),
      unused,
    ).getSession("s1");
  const known = (code: string, retryable: boolean) => Object.assign(new Error("说明"), { code, retryable });
  await expect(failing(known("TASK_BUSY", false))).rejects.toMatchObject({ retryable: true });
  await expect(failing(known("PERMISSION_DENIED", false))).rejects.toMatchObject({ retryable: false });
  await expect(failing(known("OTHER", true))).rejects.toMatchObject({ retryable: true });
  await expect(failing(new Error("管道断了"))).rejects.toBeInstanceOf(CindyError);
});

test("打开连接：没连上、被拒绝、连上，分得清", async () => {
  const open = (answer: unknown) =>
    realCindy(
      raw({}, () => Promise.resolve(answer)),
      unused,
    ).open("https://a3-118.example.com/v1/work");
  expect(await open({ ok: false, message: "超时" })).toEqual({ kind: "unreachable", reason: "超时" });
  expect(await open({ ok: true, status: 401, connectionId: "c1" })).toEqual({ kind: "refused", status: 401 });
  expect(await open({ ok: true, status: 200, connectionId: "c1" })).toEqual({
    kind: "open",
    connection: "c1",
  });
});

test("回答的几种存法都读得出来，读不懂就说", () => {
  expect(plainText("在")).toBe("在");
  expect(plainText([{ type: "thinking" }, { type: "text", text: "在" }])).toBe("在");
  expect(plainText({ role: "assistant", content: [{ type: "text", text: "在" }] })).toBe("在");
  expect(plainText({ text: "在" })).toBe("在");
  expect(() => plainText({ odd: 1 })).toThrow("读不懂");
});

const page = (answers: Readonly<Record<string, unknown>>): SameOrigin => {
  return (path) => Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve(answers[path]) });
};

test("读得懂 Cindy 的模型清单，别的电脑不在线时说清楚", async () => {
  const known = {
    id: "coast-3",
    name: "Coast 3",
    agent: "claude-code",
    providerId: "coast",
    providerName: "Coast",
    efforts: ["low"],
    defaultEffort: null,
    visible: false,
    supportsFastMode: true,
    supportsUltrafastMode: true,
  };
  const models = [known, { ...known, agent: "以后的引擎" }, { id: "读不懂" }];
  const cindy = realCindy(
    raw({}),
    page({
      "/agent-models": { ok: true, models, locations: [{ agentDeviceId: "share:1", name: "分享" }] },
      "/agent-models?agent_device_id=share%3A1": { ok: false, errorCode: "NOT_AVAILABLE", message: "x" },
      "/model-preferences": {
        ok: true,
        favorites: [{ uid: "1", providerId: "coast", modelId: "coast-3", agent: "cc", fast: "ultrafast" }],
        recents: [{ providerId: "coast", modelId: "coast-3", agent: "cc", effort: "low" }],
      },
    }),
  );
  const own = await cindy.models();
  if (own.kind !== "open") throw new Error("应该读得到");
  expect(own.entries).toHaveLength(1);
  expect(own.entries[0]).toMatchObject({ engine: "claude_code", shown: false, speeds: ["on", "ultra"] });
  expect(own.entries[0]?.usualEffort).toBeUndefined();
  expect(own.entries[0]?.permissions).toEqual(["ask", "auto", "bypassPermissions"]);
  expect(own.locations).toEqual([{ device: "share:1", name: "分享" }]);
  expect(await cindy.models("share:1")).toEqual({ kind: "closed", reason: "不在线，或者没开远程控制" });
  const favorite = { provider: "coast", model: "coast-3", engine: "claude_code" };
  expect(await cindy.preferences()).toEqual({
    favorites: [{ ...favorite, fast: "ultra" }],
    recents: [{ ...favorite, fast: "off", effort: "low" }],
  });
  const old = realCindy(raw({}), () => Promise.reject(new Error("404")));
  expect(await old.models()).toMatchObject({ kind: "closed" });
  expect(await old.preferences()).toEqual({ favorites: [], recents: [] });
});

test("选好的模型原样交给 Cindy，来源没了就说来源没了", async () => {
  const asked: unknown[] = [];
  const task = { taskId: "t1", revision: 2 };
  const cindy = realCindy(
    raw({
      create: (request) => {
        asked.push(request["route"]);
        return Promise.resolve(task);
      },
      setModel: (request) => {
        asked.push(request);
        return Promise.resolve({ status: "deferred", task });
      },
    }),
    unused,
  );
  await cindy.createSession("k", "标题");
  await cindy.createSession("k", "标题", model({ engine: "claude_code", fast: "ultra", device: "share:1" }));
  expect(await cindy.setModel({ id: "t1", revision: 1 }, model({ group: "g-1" }))).toEqual({
    id: "t1",
    revision: 2,
  });
  const route = { agentKind: "codex", providerId: "coast", model: "coast-3", effort: "low", fastMode: false };
  expect(asked).toEqual([
    undefined,
    { ...route, agentKind: "cc", fastMode: "ultrafast", agentDeviceId: "share:1" },
    { taskId: "t1", expectedRevision: 1, route: { ...route, modelGroup: "g-1" } },
  ]);
  const gone = () =>
    Promise.reject(new Error('model "coast-3" not available for codex. valid: a, b, c 请重新选择'));
  const refused = realCindy(raw({ create: gone }), unused).createSession("k", "标题", model());
  await expect(refused).rejects.toMatchObject({
    code: "ROUTE_UNAVAILABLE",
    retryable: false,
    message: '开会话失败：Error: model "coast-3" not available for codex',
  });
});

test("会话出错时，把上游的原话找出来", async () => {
  const inner = JSON.stringify({ type: "error", error: { type: "x", message: "这个账号不能用它" } });
  const message = `400 ${JSON.stringify({ error: { message: inner, code: "400" } })}`;
  const cindy = realCindy(
    raw({
      getRun: () => Promise.resolve({ taskId: "t1", status: "failed" }),
      readMessages: () =>
        Promise.resolve({ items: [{ id: "m1", role: "error", content: { message } }], nextCursor: null }),
    }),
    unused,
  );
  expect(await cindy.getRun("h1")).toEqual({ kind: "failed", reason: "这个账号不能用它" });
  expect(explain({ message: "就一句话" })).toBe("就一句话");
  expect(explain({ message: "坏的 {" })).toBe("坏的 {");
  expect(explain("别的")).toBeUndefined();
});

test("查得到主会话和协同各用的什么模型", async () => {
  const worker = {
    session_id: "w1",
    agent_kind: "claude-code",
    model: "m",
    providerId: "p",
    status: "error",
  };
  const cindy = realCindy(
    raw({
      get: () =>
        Promise.resolve({
          resolvedConfig: { agentKind: "cc", providerId: "p", model: "m", agentDeviceId: "share:1" },
        }),
      getTeam: () => Promise.resolve({ ok: true, workers: [worker, { ...worker, status: "idle" }] }),
    }),
    unused,
  );
  const runtime = { engine: "claude_code", provider: "p", model: "m" };
  expect(await cindy.runtimeOf("t1")).toEqual({ ...runtime, device: "share:1" });
  expect(await cindy.workers("t1")).toEqual([
    { session: "w1", runtime, broken: true },
    { session: "w1", runtime, broken: false },
  ]);
});

const helper = (answers: Readonly<Record<string, unknown>>, asked: unknown[] = []): RawCindy["host"] => ({
  call: (server, tool, args) => {
    asked.push([server, tool, args]);
    return Promise.resolve({ content: [{ type: "text", text: JSON.stringify(answers[tool]) }] });
  },
});

test("看得出主会话还是协同在等人，等的是什么", async () => {
  const phases = new Map([
    ["t1", "running"],
    ["w2", "running"],
  ]);
  const summaries = new Map([["w2", "等待权限确认"]]);
  const looked: unknown[] = [];
  const host: RawCindy["host"] = {
    call: (_server, _tool, args) => {
      const one = String(args["session_id"]);
      looked.push(one);
      const phase = phases.get(one);
      const summary = { current_action_summary: summaries.get(one) };
      const answer = { ok: true, phase, active: phase !== "idle", ...summary };
      return Promise.resolve({ content: [{ type: "text", text: JSON.stringify(answer) }] });
    },
  };
  const about = { agent_kind: "pi", model: "m", providerId: "p", status: "idle" };
  const workers = [
    { ...about, session_id: "w1", waitingForUser: false },
    { ...about, session_id: "w2", waitingForUser: true },
  ];
  const getTeam = () => Promise.resolve({ ok: true, workers });
  const region = { name: "cn" };
  const request = () => Promise.resolve({ ok: true, context: { region: region.name } });
  const cindy = realCindy({ ...raw({ getTeam }), request, host }, unused);
  expect(await cindy.prompt("t1")).toBeUndefined();
  expect(looked).toEqual(["t1", "w2"]);
  phases.set("w2", "needs-interaction");
  expect(await cindy.prompt("t1")).toEqual({ session: "w2", what: "approval", app: "cindycn" });
  phases.set("t1", "needs-interaction");
  summaries.set("t1", "等待别的什么");
  region.name = "global";
  expect(await cindy.prompt("t1")).toEqual({ session: "t1", what: "other", app: "cindy" });
  expect(await cindy.isBusy("t1")).toBe(true);
  phases.set("t1", "idle");
  expect(await cindy.isBusy("t1")).toBe(false);
});

test("电脑名取 Cindy 里这一台的，拿不到就不说", async () => {
  const named = (deviceName: string) => ({
    devices: [
      { deviceId: "abc", deviceName: "StudioMini", local: false },
      { deviceId: "local", deviceName, local: true },
    ],
  });
  const ask = (answers: Parameters<typeof helper>[0]) =>
    realCindy({ ...raw({}), host: helper(answers) }, unused).computer();
  expect(await ask({ host_devices: named("Desk-3F") })).toBe("Desk-3F");
  expect(await ask({ host_devices: named("Local") })).toBeUndefined();
  expect(await ask({})).toBeUndefined();
});

test("Cindy 说能自己更新才算能；更新的几种回答分得清", async () => {
  const able = (features: unknown) =>
    realCindy({ ...raw({}), host: { call: unused, capabilities: () => ({ features }) } }, unused).renews();
  expect(await able({ "plugin.selfUpdate": true })).toBe(true);
  expect(await able({ "plugin.selfUpdate": false })).toBe(false);
  expect(await able({})).toBe(false);
  expect(await realCindy(raw({}), unused).renews()).toBe(false);
  const asked: unknown[] = [];
  const renew = (answer: () => Promise<unknown>) => {
    const request = (body: unknown) => {
      asked.push(body);
      return answer();
    };
    return realCindy({ ...raw({}), request }, unused).renew();
  };
  expect(await renew(() => Promise.resolve({ ok: true, status: "updating", version: "9.0.0" }))).toBe(
    "leaving",
  );
  expect(await renew(() => Promise.resolve({ ok: true, status: "current", version: "1.0.0" }))).toBe("stays");
  expect(await renew(() => Promise.resolve({ ok: false, errorCode: "CONSENT_REQUIRED" }))).toBe("asks");
  expect(await renew(() => Promise.resolve({ ok: false, errorCode: "PLUGIN_BUSY" }))).toBe("stays");
  expect(await renew(unused)).toBe("stays");
  expect(asked[0]).toEqual({ kind: "self-update" });
});

test("让 Cindy 拉项目，拉过的直接用，拉不下来带上原话", async () => {
  const [asked, name, url]: [unknown[], string, string] = [[], "game-factory", "https://x/git/k/game.git"];
  const made = { ok: true, project_path: "/projects/game-factory" };
  const other = { working_dir: "/projects/game", alias: "game", hidden: false, exists: true };
  const answers = { list_projects: { ok: true, projects: [other] }, create_project: made };
  const cindy = realCindy({ ...raw({}), host: helper(answers, asked) }, unused);
  expect(await cindy.cloneProject(url, name)).toBe("/projects/game-factory");
  expect(asked.at(-1)).toEqual(["cindy_helper", "create_project", { repository_url: url, name }]);
  const known = { ...other, working_dir: "/projects/mine", alias: name };
  const again = realCindy({ ...raw({}), host: helper({ list_projects: { projects: [known] } }) }, unused);
  expect(await again.cloneProject(url, name)).toBe("/projects/mine");
  const hint = "Could not clone repository";
  const refused = { list_projects: { projects: [] }, create_project: { ok: false, data: { hint } } };
  const lost = realCindy({ ...raw({}), host: helper(refused) }, unused);
  await expect(lost.cloneProject(url, name)).rejects.toMatchObject({
    retryable: true,
    message: `拉项目失败：${hint} 先看这台电脑装了 Git 没有，PATH 里找不找得到它。改好后重启 Cindy`,
  });
  const slow = { ...refused, create_project: { ok: false, data: { hint: "The clone timed out." } } };
  const late = realCindy({ ...raw({}), host: helper(slow) }, unused);
  await expect(late.cloneProject(url, name)).rejects.toMatchObject({
    message: "拉项目失败：The clone timed out.",
  });
});

test("在项目里开会话：单独一份工作目录，从这张单的分支开始", async () => {
  const asked: unknown[] = [];
  const get = () => Promise.resolve({ taskId: "t1", revision: 7 });
  const targets = {
    send: (request: unknown) => {
      asked.push(request);
      return Promise.resolve({ taskId: "t1", accepted: true, delivery: "queue" });
    },
    resolve: () => Promise.reject(Object.assign(new Error("没了"), { code: "TARGET_UNAVAILABLE" })),
  };
  const cindy = realCindy({ ...raw({ get }), targets }, unused);
  const place = { project: "/projects/game", branch: "a3-118/12" };
  expect(await cindy.createSession("k", "工厂 #12", model(), place)).toEqual({ id: "t1", revision: 7 });
  expect(asked).toMatchObject([
    {
      target: { kind: "project", id: "/projects/game" },
      requestKey: "k",
      permissionMode: "auto",
      useWorktree: true,
      baseRef: "origin/a3-118/12",
      route: { model: "coast-3" },
    },
  ]);
  await cindy.createSession("review", "独立评审", model(), { ...place, branch: "HEAD", review: true });
  expect(asked.at(-1)).toMatchObject({ baseRef: "origin/HEAD", permissionMode: "ask", useWorktree: true });
  for (const permission of ["ask", "auto", "bypassPermissions"] as const) {
    await cindy.createSession("dev-" + permission, "开发", model(), { ...place, permission });
    expect(asked.at(-1)).toMatchObject({
      permissionMode: permission,
      baseRef: "origin/a3-118/12",
      useWorktree: true,
    });
    await cindy.createSession("check-" + permission, "评审", model(), {
      ...place,
      branch: "HEAD",
      review: true,
      permission,
    });
    expect(asked.at(-1)).toMatchObject({
      permissionMode: permission,
      baseRef: "origin/HEAD",
      useWorktree: true,
    });
  }
  const old = realCindy({ ...raw({ get, capabilities: () => ({}) }), targets }, unused);
  const before = asked.length;
  await expect(
    old.createSession("blocked", "开发", undefined, { ...place, permission: "ask" }),
  ).rejects.toMatchObject({ code: "TOO_OLD" });
  expect(asked).toHaveLength(before);
  const stale = realCindy(
    {
      ...raw({ get }),
      targets: {
        ...targets,
        send: () => Promise.resolve({ taskId: "old", worktreeBaseStaleReason: "not-on-remote" }),
      },
    },
    unused,
  );
  await expect(
    stale.createSession("other", "独立评审", model(), { ...place, branch: "HEAD", review: true }),
  ).rejects.toMatchObject({ code: "STALE_REVIEW" });
  expect(await cindy.hasProject("/projects/game")).toBe(false);
});

test("插话递进正在忙的会话，没赶上就收回，不留到交完以后", async () => {
  const asked: unknown[] = [];
  let delivery = "steer";
  const note = (request: unknown) => {
    asked.push(request);
    return Promise.resolve({ taskId: "t1", accepted: true, delivery });
  };
  const cindy = realCindy({ ...raw({}), targets: { send: note, resolve: unused, cancel: note } }, unused);
  const words = { target: { kind: "task", id: "t1" }, requestKey: "k", text: "要蓝的", delivery: "steer" };
  await cindy.steer("t1", "k", "要蓝的");
  expect(asked).toEqual([words]);
  delivery = "queue";
  await cindy.steer("t1", "k", "要蓝的");
  expect(asked).toEqual([words, words, { requestKey: "k" }]);
});

test("请 Cindy 把会话交来的包传出去，凭票据，不碰内容", async () => {
  const asked: unknown[] = [];
  const answers: unknown[] = [
    { ok: true, status: 409, body: "没有改动" },
    { ok: false, message: "票据无效" },
  ];
  const fetch = (request: unknown) => {
    asked.push(request);
    return Promise.resolve(answers.shift());
  };
  const cindy = realCindy(raw({}, fetch), unused);
  const upload = {
    url: "https://a.example.com/code",
    ticket: "d-1",
    field: "code",
    about: { session: "s-1" },
  };
  expect(await cindy.uploadFile("c-1", upload)).toEqual({ kind: "replied", status: 409, body: "没有改动" });
  expect(await cindy.uploadFile("c-1", upload)).toEqual({ kind: "unreachable", reason: "票据无效" });
  const uploadDir = { token: "d-1", fields: { session: "s-1" }, fileField: "code" };
  expect(asked[0]).toMatchObject({ callId: "c-1", method: "POST", uploadDir });
});

test("请 Cindy 把文件直接存进会话的文件夹", async () => {
  const asked: unknown[] = [];
  const answers: unknown[] = [
    { ok: true, status: 200, file: { file_name: "灯-1.png", bytes: 3, mime_type: "image/png" } },
    { ok: true, status: 403, body: "<Error/>" },
    { ok: false, message: "票据无效" },
  ];
  const fetch = (request: unknown) => {
    asked.push(request);
    return Promise.resolve(answers.shift());
  };
  const cindy = realCindy(raw({}, fetch), unused);
  const save = () => cindy.saveFile("c-1", "https://files.example.com/a", "t-1", "灯.png");
  expect(await save()).toEqual({ kind: "saved", name: "灯-1.png", bytes: 3 });
  expect(await save()).toEqual({ kind: "failed", reason: "存储回了 403" });
  expect(await save()).toEqual({ kind: "failed", reason: "票据无效" });
  const saveTo = { token: "t-1", filename: "灯.png" };
  expect(asked[0]).toMatchObject({ callId: "c-1", as: "file", saveTo });
});

test("归档时先归档还开着的协同会话，它们占着同一个工作目录", async () => {
  const done: unknown[] = [];
  let team: unknown[] = [];
  const getTeam = () => Promise.resolve({ ok: true, workers: team });
  const archive = (request: unknown) => {
    done.push(request);
    return Promise.resolve({});
  };
  const call = (_server: string, tool: string, request: unknown) => {
    done.push([tool, request]);
    return Promise.resolve({ content: [{ type: "text", text: JSON.stringify({ ok: true }) }] });
  };
  const cindy = realCindy({ ...raw({ getTeam, archive }), host: { call } }, unused);
  await cindy.archive("s-1");
  expect(done).toEqual([{ taskId: "s-1" }]);
  team = [{ session_id: "w-1", agent_kind: "codex", model: "m", status: "idle" }];
  await cindy.archive("s-2");
  expect(done.slice(1)).toEqual([["archive_sessions", { session_ids: ["w-1"] }], { taskId: "s-2" }]);
});

test("手上的活记在自己的文件里，两份轮着写，写坏一份还有上一份", async () => {
  const old = { runs: { r1: "老地方的" } };
  const files = new Map<string, string>();
  let trouble: string | undefined;
  const sameOrigin = () => Promise.resolve({ ok: true, status: 200, json: () => Promise.resolve(old) });
  const fs = ({ path, content, root }: Readonly<Record<string, unknown>>) => {
    const name = String(path);
    expect(root).toBe("data");
    if (trouble !== undefined) return Promise.resolve({ ok: false, message: trouble });
    if (typeof content === "string") files.set(name, content);
    const kept = files.get(name);
    if (kept === undefined)
      return Promise.resolve({ ok: false, errorCode: "NOT_FOUND", message: "文件不存在" });
    return Promise.resolve({ ok: true, content: kept });
  };
  const start = () => realCindy({ ...raw({}), fs }, sameOrigin);
  let cindy = start();
  expect(await cindy.load()).toEqual(old);
  for (const step of [1, 2, 3]) await cindy.save({ step });
  expect(files.size).toBe(2);
  cindy = start();
  expect(await cindy.load()).toEqual({ step: 3 });

  await cindy.save({ step: 4 });
  const newest = [...files].find(([, text]) => text.includes('"step":4'))?.[0] ?? "";
  files.set(newest, (files.get(newest) ?? "").slice(0, 9));
  cindy = start();
  expect(await cindy.load()).toEqual({ step: 3 });
  await cindy.save({ step: 5 });
  expect(await start().load()).toEqual({ step: 5 });

  trouble = "硬盘满了";
  await expect(cindy.load()).rejects.toThrow("硬盘满了");
  await expect(cindy.save({})).rejects.toThrow("硬盘满了");
  trouble = undefined;
  for (const name of files.keys()) files.set(name, "坏了");
  expect(await start().load()).toEqual({});
});

test("按新会话能力列权限，旧主机和没有公开权限清单的插件引擎分别处理", async () => {
  const choice = { id: "m", name: "测试", providerId: "demo", providerName: "演示" };
  const models = ["codex", "pi", "claude-code", "acp"].map((agent) => ({ ...choice, agent }));
  const source = page({ "/agent-models": { ok: true, models } });
  const current = await realCindy(raw({}), source).models();
  if (current.kind !== "open") throw new Error("应该有模型");
  expect(current.entries.map((one) => one.permissions)).toEqual([
    ["ask", "auto", "bypassPermissions"],
    ["ask", "auto", "bypassPermissions"],
    ["ask", "auto", "bypassPermissions"],
    undefined,
  ]);
  const old = await realCindy(raw({ capabilities: () => ({}) }), source).models();
  if (old.kind !== "open") throw new Error("旧主机也能选模型");
  expect(old.entries.every((one) => one.permissions?.length === 0)).toBe(true);
});
