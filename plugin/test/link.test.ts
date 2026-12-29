import { beforeEach, expect, test } from "vitest";
import type { Heard, Opened, Reply } from "../src/cindy/cindy.ts";
import { createLink, type Link, type LinkState } from "../src/link/link.ts";

const SERVER = "a3-118.example.com";
const HELLO = 'event: hello\ndata: {"protocol":1,"machine":"mac","answer_limit_bytes":500}\n\n';
const WORK = 'event: work\nid: r1\ndata: {"run":"r1","text":"你好"}\n\n';

let now: number;
let server: string | null;
let opened: Opened;
let reply: Reply;
let coming: (Heard | string)[];
let calls: string[];
let states: LinkState[];
let link: Link;

beforeEach(() => {
  now = 0;
  server = SERVER;
  opened = { kind: "open", connection: "c1" };
  reply = { kind: "replied", status: 200, body: '{"receipt":"applied"}' };
  coming = [];
  calls = [];
  states = [];
  let cursor = 0;
  link = createLink({
    nowMs: () => now,
    sleep: (ms) => {
      now += ms;
      return Promise.resolve();
    },
    report: (state) => states.push(state),
    cindy: {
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
      post: (url, body) => {
        calls.push(`发送 ${url} ${body}`);
        return Promise.resolve(reply);
      },
    },
  });
});

const last = (): LinkState | undefined => states.at(-1);

test("连上，报到，收活；一条消息分几次到也不会丢", async () => {
  coming.push(HELLO.slice(0, 20), HELLO.slice(20) + WORK.slice(0, 30), `${WORK.slice(30)}:\n\n`);
  expect(await link.next(0)).toEqual([]);
  expect(await link.next(0)).toEqual([]);
  expect(last()).toEqual({ kind: "online", server: SERVER, machine: "mac" });
  expect(link.answerLimitBytes()).toBe(500);
  expect(await link.next(0)).toEqual([{ run: "r1", text: "你好" }]);
  expect(calls).toEqual([`打开 https://${SERVER}/v1/work`]);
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
  const triedAt: number[] = [];
  while (triedAt.length < 8) {
    const before = calls.length;
    await link.next(0);
    if (calls.length > before) triedAt.push(now);
  }
  expect(last()).toEqual({ kind: "offline", server: SERVER, reason: "口令不对" });
  const gaps = triedAt.slice(1).map((at, index) => at - (triedAt[index] ?? 0));
  expect(gaps).toEqual([1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000]);
});

test("太久没有心跳就当断了，重新连", async () => {
  coming.push(HELLO);
  await link.next(20_000);
  for (let round = 0; round < 3; round += 1) await link.next(20_000);
  expect(last()).toMatchObject({ kind: "offline", reason: "太久没有收到 Server 的消息" });
  coming.push(HELLO);
  while (last()?.kind !== "online") await link.next(0);
  expect(calls).toEqual([`打开 https://${SERVER}/v1/work`, "关掉 c1", `打开 https://${SERVER}/v1/work`]);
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
  expect(await link.next(0)).toEqual([{ run: "r1", text: "你好" }]);
  expect(last()).toMatchObject({ kind: "offline", reason: "Server 断开了连接" });
});

test("版本对不上或内容读不懂，说明要更新", async () => {
  coming.push(HELLO.replace('"protocol":1', '"protocol":2'));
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
    expect(await link.submit("r1", result)).toEqual({ kind: expected });
  }
  const lacks = [
    ["missing_files", "files"],
    ["missing_description", "words"],
    ["not_public", "words"],
  ] as const;
  for (const [code, what] of lacks) {
    reply = { kind: "replied", status: 409, body: JSON.stringify({ code, message: "补一下" }) };
    expect(await link.submit("r1", result)).toEqual({ kind: "incomplete", what, reason: "补一下" });
  }
  reply = { kind: "replied", status: 409, body: JSON.stringify({ code: "新版才有的", message: "不收" }) };
  expect(await link.submit("r1", result)).toEqual({ kind: "refused" });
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
  reply = { kind: "replied", status: 504, body: "<html>" };
  expect(await link.check("r1")).toEqual({ ok: false, reason: "Server 回了 504" });
});
