import { spawn, type ChildProcess } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { existsSync } from "node:fs";
import { createServer, type Server } from "node:http";
import { afterEach, expect, test } from "vitest";
import { z } from "zod";
import type { Cindy } from "../src/cindy/cindy.ts";
import { FileLink, RunView, SayReply, type FileKind } from "../src/generated/protocol.ts";
import { createHttpLink } from "../src/link/http.ts";
import type { Link, LinkState } from "../src/link/link.ts";
import { useTool } from "../src/roles/hand-in.ts";
import { createMachine } from "../src/roles/machine.ts";
import { FakeCindy } from "./fake-cindy.ts";

const use = (link: Link, tool: string, args: unknown) =>
  useTool(
    {
      link,
      session: "s-1",
      save: () => Promise.reject(new Error("用不到")),
      inspect: () => Promise.resolve({ ok: true }),
      sheet: () => Promise.reject(new Error("用不到")),
      wait: () => Promise.resolve("nobody"),
      push: () => Promise.reject(new Error("用不到")),
      asking: () => Promise.reject(new Error("用不到")),
      settled: () => undefined,
      alive: () => undefined,
    },
    tool,
    args,
  );

const PROGRAM = `server/target/debug/a3-118${process.platform === "win32" ? ".exe" : ""}`;
const [ADMIN, MAC] = ["a".repeat(40), "m".repeat(40)];
const PORT = 18_400 + (process.pid % 1_000);
const SERVER = `127.0.0.1:${PORT}`;

const NOT_BUILT = !existsSync(PROGRAM) && process.env["CI"] === undefined;

let running: ChildProcess | undefined;

const shelf = new Map<string, Buffer>();
let store: Server | undefined;

async function openStore(): Promise<Record<string, string>> {
  shelf.clear();
  const opened = createServer((request, response) => {
    const key = decodeURIComponent((request.url ?? "").split("?")[0] ?? "");
    const parts: Buffer[] = [];
    request.on("data", (part: Buffer) => parts.push(part));
    request.on("end", () => {
      const body = Buffer.concat(parts);
      if (request.method !== "PUT") {
        const found = shelf.get(key);
        response.writeHead(found ? 200 : 404, found ? { "Content-Length": found.length } : {});
        response.end(request.method === "HEAD" ? undefined : found);
        return;
      }
      const md5 = createHash("md5").update(body).digest("base64");
      const status = request.headers["content-md5"] !== md5 ? 400 : shelf.has(key) ? 412 : 200;
      if (status === 200) shelf.set(key, body);
      response.writeHead(status).end();
    });
  });
  store = opened;
  opened.listen(PORT + 1_000, "127.0.0.1");
  await once(opened, "listening");
  return {
    A3_FILES_KIND: "s3",
    A3_FILES_ENDPOINT: `http://127.0.0.1:${PORT + 1_000}`,
    A3_FILES_REGION: "auto",
    A3_FILES_BUCKET: "my-factory",
    A3_FILES_KEY_ID: "id",
    A3_FILES_KEY_SECRET: "secret",
  };
}

async function start(files: Record<string, string> = {}): Promise<void> {
  const own = { A3_LISTEN: SERVER, A3_ADMIN_TOKEN: ADMIN, A3_MACHINES: `mac=${MAC}` };
  const env = { ...process.env, ...own, ...files };
  running = spawn(PROGRAM, ["serve"], { env, stdio: "ignore" });
  await expect.poll(async () => (await fetch(`http://${SERVER}/healthz`)).ok, { timeout: 5_000 }).toBe(true);
}

async function stop(): Promise<void> {
  store?.close();
  store = undefined;
  if (!running) return;
  const gone = once(running, "exit");
  running.kill();
  await gone;
  running = undefined;
}

afterEach(stop);

async function admin<T extends z.ZodType>(shape: T, path: string, body?: unknown): Promise<z.infer<T>> {
  const headers = { Authorization: `Bearer ${ADMIN}`, "Content-Type": "application/json" };
  const init = body === undefined ? { headers } : { method: "POST", headers, body: JSON.stringify(body) };
  return shape.parse(await (await fetch(`http://${SERVER}${path}`, init)).json());
}

const say = async (text: string, continues?: string, expects: FileKind[] = []): Promise<string> => {
  const body = { machine: "mac", text, expects, ...(continues ? { continues } : {}) };
  return (await admin(SayReply, "/v1/admin/say", body)).run;
};

function network(
  token: string,
): Pick<
  Cindy,
  "server" | "computer" | "renews" | "renew" | "open" | "read" | "close" | "post" | "uploadFile"
> {
  const lines = new Map<string, { text: string; closed: boolean; stop: AbortController }>();
  const plain = (url: string) => url.replace("https://", "http://");
  const headers = { Authorization: `Bearer ${token}`, "Content-Type": "application/json" };
  return {
    uploadFile: () => Promise.reject(new Error("用不到")),
    server: () => Promise.resolve(SERVER),
    renews: () => Promise.resolve(false),
    renew: () => Promise.resolve("stays"),
    open: async (url) => {
      const line = { text: "", closed: false, stop: new AbortController() };
      try {
        const response = await fetch(plain(url), { headers, signal: line.stop.signal });
        if (!response.ok || !response.body) return { kind: "refused", status: response.status };
        const body = response.body.pipeThrough(new TextDecoderStream());
        const pump = async () => {
          for await (const part of body) line.text += part;
        };
        void pump()
          .catch(() => undefined)
          .finally(() => (line.closed = true));
      } catch {
        return { kind: "unreachable", reason: "连不上" };
      }
      const connection = `c${lines.size + 1}`;
      lines.set(connection, line);
      return { kind: "open", connection };
    },
    read: async (connection, cursor) => {
      await new Promise((done) => setTimeout(done, 20));
      const line = lines.get(connection);
      if (!line) return { kind: "lost", reason: "没有这条连接" };
      const text = line.text.slice(cursor);
      return { kind: "text", text, cursor: cursor + text.length, closed: line.closed };
    },
    close: (connection) => {
      lines.get(connection)?.stop.abort();
      return Promise.resolve();
    },
    computer: () => Promise.resolve("Studio-2"),
    post: async (url, body) => {
      try {
        const response = await fetch(plain(url), { method: "POST", headers, body });
        return { kind: "replied", status: response.status, body: await response.text() };
      } catch {
        return { kind: "unreachable", reason: "连不上" };
      }
    },
  };
}

function plug(cindy: FakeCindy, token = MAC) {
  const states: LinkState[] = [];
  const sleep = (ms: number) => new Promise<void>((done) => setTimeout(done, Math.min(ms, 20)));
  const link = createHttpLink({
    version: "0.5.0",
    random: () => 0.5,
    cindy: network(token),
    nowMs: () => Date.now(),
    sleep,
    report: (state) => states.push(state),
  });
  const machine = createMachine({ cindy, link, nowMs: () => Date.now() });
  const until = async (ready: () => boolean | Promise<boolean>): Promise<void> => {
    const deadline = Date.now() + 8_000;
    while (!(await ready())) {
      if (Date.now() > deadline) throw new Error(`等太久了，最后的状态是 ${JSON.stringify(states.at(-1))}`);
      await machine.step();
    }
  };
  return { states, until, link };
}

test.skipIf(NOT_BUILT)("和真的 Server 说两句话，中间断开重连", { timeout: 30_000 }, async () => {
  await start();
  const cindy = new FakeCindy();
  const first = await say("你好");
  const before = plug(cindy);
  await before.until(() => cindy.sent.has(`host-${first}`));

  const after = plug(cindy);
  cindy.finish(first, "在");
  await after.until(async () => (await admin(RunView, `/v1/runs/${first}`)).state.kind === "finished");
  expect(cindy.sent.size).toBe(1);

  const second = await say("我上一句说了什么", first);
  await after.until(() => cindy.sent.has(`host-${second}`));
  cindy.finish(second, "你说了你好");
  await after.until(async () => (await admin(RunView, `/v1/runs/${second}`)).state.kind === "finished");
  const view = await admin(RunView, `/v1/runs/${second}`);
  expect(view.state).toMatchObject({ result: { kind: "answered", answer: "你说了你好" } });
  expect(cindy.sessions.size).toBe(1);
});

test.skipIf(NOT_BUILT)("Server 重启后自己连回来", { timeout: 30_000 }, async () => {
  await start();
  const cindy = new FakeCindy();
  const { states, until } = plug(cindy);
  await until(() => states.at(-1)?.kind === "online");
  await stop();
  await until(() => states.at(-1)?.kind === "offline");
  await start();
  await until(() => states.at(-1)?.kind === "online");
  const run = await say("还在吗");
  await until(() => cindy.sent.has(`host-${run}`));
});

test.skipIf(NOT_BUILT)("口令不对，连不上也派不了活", { timeout: 30_000 }, async () => {
  await start();
  const { states, until } = plug(new FakeCindy(), "x".repeat(40));
  await until(() => states.at(-1)?.kind === "offline");
  expect(states.at(-1)).toMatchObject({ reason: "工厂不认识这台电脑，可能被移除了。断开再连一次，重新接入" });
});

test.skipIf(NOT_BUILT)("会话做出文件，直接传到存储，少一样会催", { timeout: 30_000 }, async () => {
  await start(await openStore());
  const cindy = new FakeCindy();
  const { until, link } = plug(cindy);
  const run = await say("做一盏灯", undefined, ["image", "document"]);
  await until(() => cindy.sent.has(`host-${run}`));
  const Commands = z.object({ files: z.array(z.object({ name: z.string(), upload: z.string() })) });
  const handIn = async (name: string, text: string) => {
    const body = Buffer.from(text);
    const md5 = createHash("md5").update(body).digest("hex");
    const reply = await use(link, "hand_in", { run, files: [{ name, bytes: body.length, md5 }] });
    if (!reply.ok) throw new Error(reply.message);
    const command = Commands.parse(reply.result).files[0]?.upload ?? "";
    const headers = new Headers();
    for (const [, key = "", value = ""] of command.matchAll(/-H "([^:]+): ([^"]+)"/gu))
      headers.set(key, value);
    const url = /"(http[^"]+)"$/u.exec(command)?.[1] ?? "";
    return (await fetch(url, { method: "PUT", headers, body })).status;
  };
  expect(await handIn("正面 1.png", "一张图")).toBe(200);
  const half = await use(link, "hand_in_done", { run });
  expect(half.ok).toBe(false);
  expect(JSON.stringify(half)).toContain("还缺：文档");
  cindy.finish(run, "好了");
  await until(() => cindy.sent.has(`host-${run}-remind-1`));
  expect(await handIn("说明.md", "# 说明")).toBe(200);
  expect(await use(link, "hand_in_done", { run })).toMatchObject({ ok: true });
  cindy.finish(`${run}-remind-1`, "补上了");
  await until(async () => (await admin(RunView, `/v1/runs/${run}`)).state.kind === "finished");
  const view = await admin(RunView, `/v1/runs/${run}`);
  expect(view.files?.map(({ name, stored }) => [name, stored])).toEqual([
    ["正面 1.png", true],
    ["说明.md", true],
  ]);
  const { url } = await admin(FileLink, `/v1/runs/${run}/files/2`);
  expect(await (await fetch(url)).text()).toBe("# 说明");
});
