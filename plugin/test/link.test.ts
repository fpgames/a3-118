import { beforeEach, expect, test } from "vitest";
import type { Heard, Opened, Renewed, Reply } from "../src/cindy/cindy.ts";
import { createHttpLink } from "../src/link/http.ts";
import { AWAY, type Link, type LinkState } from "../src/link/link.ts";

const SERVER = "a3-118.example.com";
const GIVEN = { run: "r1", text: "你好", delivers: true, team: false };
const HELLO = 'event: hello\ndata: {"protocol":3,"machine":"mac","answer_limit_bytes":500,"open":["r1"]}\n\n';
const WORK = `event: work\nid: r1\ndata: ${JSON.stringify(GIVEN)}\n\n`;

let now: number;
let sample: number;
let server: string | null;
let opened: Opened;
const computer = "Desk-3F";
let reply: Reply;
let coming: (Heard | string)[];
let calls: string[];
let states: LinkState[];
let link: Link;
let nap: () => Promise<void>;
let renewed: Renewed | undefined;

beforeEach(() => {
  now = 0;
  sample = 1 - Number.EPSILON;
  nap = () => Promise.resolve();
  renewed = undefined;
  server = SERVER;
  opened = { kind: "open", connection: "c1" };
  reply = { kind: "replied", status: 200, body: '{"receipt":"applied"}' };
  coming = [];
  calls = [];
  states = [];
  let cursor = 0;
  link = createHttpLink({
    version: "0.5.0",
    nowMs: () => now,
    random: () => sample,
    sleep: (ms) => {
      now += ms;
      return nap();
    },
    report: (state) => states.push(state),
    cindy: {
      uploadFile: (call, { url, ticket, field, about }) => {
        calls.push([call, url, ticket, field, JSON.stringify(about)].join(" "));
        return Promise.resolve(reply);
      },
      server: () => Promise.resolve(server),
      open: (url) => {
        calls.push(`打开 ${url}`);
        return Promise.resolve(opened);
      },
      read: (_connection, _cursor, waitMs) => {
        const next = coming.shift();
        if (next === undefined) now += waitMs;
        cursor += 1;
        return Promise.resolve(
          typeof next === "object" ? next : { kind: "text", text: next ?? "", cursor, closed: false },
        );
      },
      close: (connection) => {
        calls.push(`关掉 ${connection}`);
        return Promise.resolve();
      },
      renews: () => Promise.resolve(renewed !== undefined),
      renew: () => {
        calls.push("让 Cindy 更新");
        return Promise.resolve(renewed ?? "stays");
      },
      computer: () => {
        calls.push("看电脑名");
        return Promise.resolve(computer);
      },
      post: (url, body) => {
        calls.push(`发送 ${url} ${body}`);
        return Promise.resolve(reply);
      },
    },
  });
});

const last = (): LinkState | undefined => states.at(-1);

test("预告不打断接单，过期后消失，强制升级时给出版本并停止接单", async () => {
  const event = (minimum: string, required = false) =>
    `event: plugin_update\ndata: ${JSON.stringify({ minimum, required })}\n\n`;
  coming.push(HELLO + event("0.16.0") + WORK, event("坏版本"), event(""), event("0.16.0", true) + WORK);
  expect((await link.next(0)).works).toEqual([GIVEN]);
  expect(last()).toMatchObject({ kind: "online", minimum: "0.16.0" });
  await link.next(0);
  expect(last()).toMatchObject({ kind: "online", minimum: "0.16.0" });
  await link.next(0);
  expect(last()).toEqual({ kind: "online", server: SERVER, machine: "mac" });
  expect((await link.next(0)).works).toEqual([]);
  expect(last()).toMatchObject({ kind: "offline", minimum: "0.16.0" });
});

test("连上，报到，收活；一条消息分几次到也不会丢", async () => {
  coming.push(HELLO.slice(0, 20), HELLO.slice(20) + WORK.slice(0, 30), `${WORK.slice(30)}:\n\n`);
  expect((await link.next(0)).works).toEqual([]);
  expect((await link.next(0)).works).toEqual([]);
  expect(last()).toEqual({ kind: "online", server: SERVER, machine: "mac" });
  expect(link.answerLimitBytes()).toBe(500);
  expect((await link.next(0)).works).toEqual([GIVEN]);
  expect(calls).toEqual([`打开 https://${SERVER}/v1/work?version=0.5.0`]);
});

const CALL = "event: renew\ndata: {}\n\n";
const TOO_OLD = 'event: plugin_update\ndata: {"minimum":"0.16.0","required":true}\n\n';
const LINE = `https://${SERVER}/v1/work?version=0.5.0`;

test("工厂叫它更新，先断开再让 Cindy 装；装的时候谁催都不连，两分钟还在就连回去", async () => {
  renewed = "leaving";
  coming.push(HELLO + CALL);
  await link.next(0);
  expect(calls).toEqual([`打开 ${LINE}&renews=itself`, "关掉 c1", "让 Cindy 更新"]);
  expect(last()).toEqual({ kind: "renewing", server: SERVER });
  expect(await link.ready()).toBe(false);
  while (now < 118_000) await link.next(0);
  expect(calls).toHaveLength(3);
  coming.push(HELLO);
  await link.next(0);
  await link.next(0);
  expect(last()?.kind).toBe("online");
});

test.each([
  ["没有新版或者没装成，马上连回去接着干活", "stays", "itself"],
  ["新版要人确认，连回去时说一声", "asks", "asks"],
] as const)("%s", async (_, outcome, says) => {
  renewed = outcome;
  coming.push(HELLO + CALL, HELLO);
  await link.next(0);
  await link.next(0);
  expect(last()?.kind).toBe("online");
  expect(calls.slice(2)).toEqual(["让 Cindy 更新", `打开 ${LINE}&renews=${says}`]);
  expect(now).toBe(0);
});

test("工厂嫌它太旧，它自己去更新，十分钟试一次", async () => {
  renewed = "stays";
  const tries = () => calls.filter((call) => call === "让 Cindy 更新").length;
  const refused = async (untilMs: number) => {
    while (now < untilMs) {
      coming = [TOO_OLD];
      await link.next(0);
    }
  };
  await refused(1);
  expect(tries()).toBe(1);
  expect(last()).toMatchObject({ kind: "offline", minimum: "0.16.0" });
  await refused(9 * 60_000);
  expect(tries()).toBe(1);
  await refused(11 * 60_000);
  expect(tries()).toBe(2);
});

test("老的 Cindy 不会更新插件，就不说自己会，叫了也只是重连", async () => {
  coming.push(HELLO + CALL, HELLO);
  await link.next(0);
  await link.next(0);
  expect(calls).toEqual([`打开 ${LINE}`, "关掉 c1", `打开 ${LINE}`]);
});

test("没填地址就不连，填了马上连，删了马上断", async () => {
  server = null;
  await link.next(20_000);
  expect(calls).toEqual([]);
  server = SERVER;
  coming.push(HELLO);
  await link.next(0);
  expect(last()?.kind).toBe("online");
  server = null;
  await link.next(0);
  expect(last()).toEqual({ kind: "unset" });
  expect(calls.at(-1)).toBe("关掉 c1");
});

test("口令不对会说清楚，隔一会儿再试，越隔越久", async () => {
  opened = { kind: "refused", status: 401 };
  reply = { kind: "replied", status: 401, body: '{"code":"unauthorized","message":"口令不对"}' };
  const triedAt: number[] = [];
  while (triedAt.length < 8) {
    const before = calls.length;
    await link.next(0);
    if (calls.length > before) triedAt.push(now);
  }
  expect(last()).toEqual({
    kind: "offline",
    server: SERVER,
    reason: "工厂不认识这台电脑，可能被移除了。断开再连一次，重新接入",
  });
  const gaps = triedAt.slice(1).map((at, index) => at - (triedAt[index] ?? 0));
  expect(gaps).toEqual([1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000]);
});

test("同一时间掉线的机器错开重连，收到报到确认后从第一档重新开始", async () => {
  opened = { kind: "unreachable", reason: "断了" };
  sample = 0;
  await link.next(0);
  sample = 0.5;
  await link.next(0);
  expect(now).toBe(500);
  await link.next(0);
  await link.next(0);
  expect(now).toBe(2_000);
  opened = { kind: "open", connection: "c2" };
  coming.push(HELLO, { kind: "lost", reason: "又断了" });
  await link.next(0);
  await link.next(0);
  await link.next(0);
  expect(now).toBe(2_750);
});

test("新电脑等工厂同意时一直显示短号，同意了自己连上", async () => {
  opened = { kind: "refused", status: 401 };
  reply = { kind: "replied", status: 200, body: '{"number":"K7QF-2M9D"}' };
  await link.next(0);
  expect(last()).toEqual({ kind: "knocking", server: SERVER, number: "K7QF-2M9D" });
  expect(calls).toContain(`发送 https://${SERVER}/v1/knock {"name":"Desk-3F"}`);
  const knocked = () => calls.filter((call) => call.includes("/v1/knock")).length;
  while (now < 50_000) await link.next(0);
  expect(knocked()).toBeGreaterThan(12);
  expect(calls.filter((call) => call === "看电脑名")).toHaveLength(1);
  expect(last()).toMatchObject({ kind: "knocking" });
  opened = { kind: "open", connection: "c1" };
  coming.push(HELLO);
  const from = now;
  while (last()?.kind !== "online") await link.next(0);
  expect(now - from).toBeLessThan(10_000);
});

test("太久没有心跳就当断了，重新连", async () => {
  coming.push(HELLO);
  await link.next(20_000);
  for (let round = 0; round < 3; round += 1) await link.next(20_000);
  expect(last()).toMatchObject({ kind: "offline", reason: "太久没有收到 Server 的消息" });
  coming.push(HELLO);
  while (last()?.kind !== "online") await link.next(0);
  expect(calls).toEqual([
    `打开 https://${SERVER}/v1/work?version=0.5.0`,
    "关掉 c1",
    `打开 https://${SERVER}/v1/work?version=0.5.0`,
  ]);
});

test("有心跳就一直连着", async () => {
  coming.push(HELLO);
  await link.next(20_000);
  for (let round = 0; round < 60; round += 1) {
    now += 15_000;
    coming.push(":\n\n");
    await link.next(20_000);
  }
  expect(last()?.kind).toBe("online");
});

test("断开时带来的最后一件活不会丢", async () => {
  coming.push({ kind: "text", text: HELLO + WORK, cursor: 1, closed: true });
  expect((await link.next(0)).works).toEqual([GIVEN]);
  expect(last()).toMatchObject({ kind: "offline", reason: "Server 断开了连接" });
});

test("版本对不上或内容读不懂，说明要更新", async () => {
  coming.push(HELLO.replace('"protocol":3', '"protocol":4'));
  await link.next(0);
  expect(last()).toMatchObject({ kind: "offline", reason: "和 Server 的版本对不上，需要更新插件" });
  now += 60_000;
  coming.push("event: hello\ndata: 不是 JSON\n\n");
  await link.next(0);
  expect(last()).toMatchObject({ reason: "读不懂 Server 发来的内容，可能需要更新插件" });
});

test("交结果：收下、不认、稍后再交，分得清", async () => {
  const result = { kind: "failed", reason: "没做成" } as const;
  expect(await link.submit("r1", result)).toEqual({ kind: "later" });
  coming.push(HELLO);
  await link.next(0);
  expect(await link.submit("r1", result)).toEqual({ kind: "taken" });
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/result ${JSON.stringify(result)}`);
  const refusal = JSON.stringify({ code: "unknown_run", message: "没有这个执行编号" });
  const cases = [
    [{ kind: "replied", status: 404, body: refusal }, "refused"],
    [{ kind: "replied", status: 404, body: "<html>找不到</html>" }, "later"],
    [{ kind: "replied", status: 401, body: refusal }, "later"],
    [{ kind: "replied", status: 502, body: "" }, "later"],
    [{ kind: "unreachable", reason: "断网" }, "later"],
  ] as const;
  for (const [given, expected] of cases) {
    reply = given;
    expect(await link.submit("r1", result)).toMatchObject({ kind: expected });
  }
  const refused = [
    ["missing_files", "incomplete"],
    ["not_public", "refused"],
    ["新版才有的", "refused"],
  ] as const;
  for (const [code, kind] of refused) {
    reply = { kind: "replied", status: 409, body: JSON.stringify({ code, message: "补一下" }) };
    expect(await link.submit("r1", result)).toEqual({ kind, reason: "补一下" });
  }
});

test("报文件和核对：说得清为什么不行", async () => {
  const files = [{ name: "a.png", bytes: 1, md5: "0".repeat(32) }];
  expect(await link.offer("r1", files)).toMatchObject({ ok: false });
  coming.push(HELLO);
  await link.next(0);
  reply = { kind: "replied", status: 200, body: JSON.stringify({ files: [{ number: 1, name: "a.png" }] }) };
  expect(await link.offer("r1", files)).toEqual({
    ok: true,
    value: { files: [{ number: 1, name: "a.png" }] },
  });
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/files ${JSON.stringify({ files })}`);
  reply = {
    kind: "replied",
    status: 502,
    body: JSON.stringify({ code: "storage_failed", message: "连不上产物存储" }),
  };
  expect(await link.check("r1")).toEqual({ ok: false, reason: "连不上产物存储" });
  reply = { kind: "replied", status: 418, body: "<html>" };
  expect(await link.check("r1")).toEqual({ ok: false, reason: "Server 回了 418" });
});

test("报到时知道哪些还没做完，之后听得到哪些不用做了", async () => {
  coming.push(HELLO + 'event: dropped\ndata: {"run":"r9"}\n\n');
  expect(await link.next(0)).toEqual({
    works: [],
    dropped: ["r9"],
    looks: [],
    replies: [],
    remarks: [],
    tidies: [],
    open: ["r1"],
  });
  coming.push(WORK);
  expect(await link.next(0)).toEqual({
    works: [GIVEN],
    dropped: [],
    looks: [],
    replies: [],
    remarks: [],
    tidies: [],
  });
});

test("说清是哪个会话在做，没说成就返回 false", async () => {
  expect(await link.attach("r1", "s-1")).toBe(false);
  coming.push(HELLO);
  await link.next(0);
  reply = { kind: "replied", status: 200, body: JSON.stringify({ receipt: "applied" }) };
  expect(await link.attach("r1", "s-1")).toBe(true);
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/session {"session":"s-1"}`);
});

test("会话在等人时说一声，不等了也说一声", async () => {
  coming.push(HELLO);
  await link.next(0);
  reply = { kind: "replied", status: 200, body: JSON.stringify({ receipt: "applied" }) };
  expect(await link.prompted("r1", { what: "question", session: "s-1", app: "cindy" })).toBe(true);
  const body = '{"prompt":{"what":"question","session":"s-1","app":"cindy"}}';
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/prompt ${body}`);
  expect(await link.prompted("r1", undefined)).toBe(true);
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/prompt {}`);
});

test("把会话的问题交给工厂，听得到答案，收到了说一声", async () => {
  coming.push(HELLO + 'event: reply\ndata: {"run":"r1","number":2,"by":"someone","text":"暖光"}\n\n');
  const told = { run: "r1", number: 2, by: "someone", text: "暖光" };
  expect((await link.next(0)).replies).toEqual([told]);
  reply = { kind: "replied", status: 200, body: JSON.stringify({ receipt: "applied" }) };
  expect(await link.question("r1", { question: "暖光还是冷光" })).toMatchObject({ ok: true });
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/question {"question":"暖光还是冷光"}`);
  expect(await link.heard("r1", 2)).toBe(true);
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/replies/2 {}`);
  reply = { kind: "replied", status: 409, body: JSON.stringify({ code: "not_ready", message: "还没答" }) };
  expect(await link.question("r1", { question: "多高" })).toEqual({ ok: false, reason: "还没答" });
});

test("听得到做到一半说的话，递到了说一声", async () => {
  coming.push(HELLO + 'event: remark\ndata: {"run":"r1","number":2,"by":"someone","text":"要蓝的"}\n\n');
  expect((await link.next(0)).remarks).toEqual([{ run: "r1", number: 2, by: "someone", text: "要蓝的" }]);
  reply = { kind: "replied", status: 200, body: JSON.stringify({ receipt: "applied" }) };
  expect(await link.nudged("r1", 2)).toBe(true);
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/remarks/2 {}`);
});

test("工厂说哪个会话可以清了，清完说一声", async () => {
  coming.push(HELLO + 'event: tidy\ndata: {"run":"r1","session":"s-1"}\n\n');
  expect((await link.next(0)).tidies).toEqual([{ run: "r1", session: "s-1" }]);
  reply = { kind: "replied", status: 200, body: JSON.stringify({ receipt: "applied" }) };
  expect(await link.tidied("r1")).toBe(true);
  expect(calls.at(-1)).toBe(`发送 https://${SERVER}/v1/runs/r1/tidied {}`);
});

test("代码包传到这一次执行的地址，回来的读成交了多少", async () => {
  const code = { commit: "a1", commits: 1, files: 1, added: 1, removed: 0 };
  expect(await link.code("r1", "call", "s1", "ticket")).toMatchObject({ ok: false });
  coming.push(HELLO);
  await link.next(0);
  reply = { kind: "replied", status: 200, body: JSON.stringify(code) };
  expect(await link.code("r1", "call", "s1", "ticket")).toEqual({ ok: true, value: code });
  expect(calls).toEqual([
    `打开 https://${SERVER}/v1/work?version=0.5.0`,
    `call https://${SERVER}/v1/runs/r1/code ticket code {"session":"s1"}`,
  ]);
  const refusal = { code: "bad_code", message: "没有改动" };
  reply = { kind: "replied", status: 409, body: JSON.stringify(refusal) };
  expect(await link.code("r1", "call", "s1", "ticket")).toEqual({ ok: false, reason: "没有改动" });
});

test("仅在报到后回送有效探测编号，探测失败不打断同批派活", async () => {
  const probe = 'event: probe\ndata: "roundtrip7"\n\n';
  reply = { kind: "unreachable", reason: "超时" };
  coming.push(probe + HELLO + 'event: probe\ndata: "../work"\n\n' + probe + WORK);
  expect(await link.next(0)).toMatchObject({ works: [GIVEN], looks: [] });
  expect(calls.filter((call) => call.startsWith("发送"))).toEqual([
    `发送 https://${SERVER}/v1/probes/roundtrip7 {}`,
  ]);
  expect(link.state()).toMatchObject({ kind: "online" });
});

test("工厂要看模型时，用它给的编号交回去", async () => {
  coming.push(HELLO + 'event: look\ndata: {"look":"l1"}\n\n');
  expect(await link.next(0)).toMatchObject({ looks: ["l1"] });
  expect(await link.show("l1", { places: [] })).toBe(true);
  expect(calls.at(-1)).toContain(`https://${SERVER}/v1/looks/l1`);
  reply = { kind: "replied", status: 401, body: "{}" };
  expect(await link.show("l1", { places: [] })).toBe(false);
});

test("报到时告诉有哪几个项目、从哪里拉，拉好了说一声", async () => {
  const link1 = '{"name":"game","path":"/git/k/game.git","repo":"someone/game"}';
  const link2 = '{"name":"tool","path":"/git/k/tool.git","repo":"someone/tool"}';
  const rest = `"open":[],"repo":${link1},"repos":[${link1},${link2}]`;
  coming.push(HELLO.replace('"open":["r1"]', rest));
  const at = (name: string) => ({ id: `someone/${name}`, name, url: `https://${SERVER}/git/k/${name}.git` });
  expect((await link.next(0)).repos).toEqual([at("game"), at("tool")]);
  expect(await link.prepared("someone/tool", { kind: "ready" })).toBe(true);
  expect(calls.at(-1)).toContain(`https://${SERVER}/v1/project?repo=someone%2Ftool`);
});

test("旧工厂只说一个项目，也接得上；一个都不给就是空的", async () => {
  coming.push(HELLO.replace('"open":["r1"]', '"open":[],"repo":{"name":"game","path":"/git/k/game.git"}'));
  const only = { id: "game", name: "game", url: `https://${SERVER}/git/k/game.git` };
  expect((await link.next(0)).repos).toEqual([only]);
  coming.push(HELLO.replace('"open":["r1"]', '"open":[],"repos":[]'));
  expect((await link.next(0)).repos).toEqual([]);
  coming.push(HELLO);
  expect((await link.next(0)).repos).toBeUndefined();
});

test("断线时先替会话等着，连上就接着做，等太久才说连不上", async () => {
  coming.push(HELLO);
  await link.next(0);
  expect(await link.ready()).toBe(true);
  expect(now).toBe(0);

  opened = { kind: "unreachable", reason: "没开" };
  coming.push({ kind: "lost", reason: "断了" });
  await link.next(0);
  expect(last()).toMatchObject({ kind: "offline" });
  expect(await link.ready()).toBe(false);
  expect(now).toBeGreaterThanOrEqual(25_000);
  expect(now).toBeLessThan(30_000);

  const failed = () => calls.filter((call) => call.startsWith("打开")).length;
  while (failed() < 9) await link.next(0);
  opened = { kind: "open", connection: "c2" };
  coming.push(HELLO);
  let busy = false;
  nap = async () => {
    if (busy) return;
    busy = true;
    await link.next(0);
    busy = false;
  };
  const from = now;
  expect(await link.ready()).toBe(true);
  expect(now - from).toBeLessThan(10_000);
});

test("Server 正在关掉或者还没起来，都算连不上，不当成拒绝", async () => {
  coming.push(HELLO);
  await link.next(0);
  const away = { ok: false, reason: AWAY };
  reply = { kind: "replied", status: 502, body: "<html>502</html>" };
  expect(await link.check("r1")).toEqual(away);
  reply = { kind: "replied", status: 503, body: JSON.stringify({ code: "stopping", message: "正在关" }) };
  expect(await link.check("r1")).toEqual(away);
  reply = { kind: "unreachable", reason: "超时" };
  expect(await link.check("r1")).toEqual(away);
  reply = { kind: "replied", status: 403, body: "<html>403</html>" };
  expect(await link.check("r1")).toEqual({ ok: false, reason: "Server 回了 403" });
});

test("入口拥堵至少等一秒，稍后还能重交", async () => {
  sample = 0;
  opened = { kind: "refused", status: 503 };
  await link.next(0);
  await link.next(0);
  expect(now).toBe(1_000);
  opened = { kind: "open", connection: "c2" };
  coming.push(HELLO);
  await link.next(0);
  reply = { kind: "replied", status: 503, body: JSON.stringify({ code: "full", message: "正忙" }) };
  expect(await link.check("r1")).toEqual({ ok: false, reason: AWAY });
  expect(await link.submit("r1", { kind: "answered", session: "s1", answer: "ok" })).toEqual({
    kind: "later",
  });
});
