import { spawn, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import { existsSync } from "node:fs";
import { afterEach, expect, test } from "vitest";
import { z } from "zod";
import type { Cindy } from "../src/cindy/cindy.ts";
import { RunView, SayReply } from "../src/generated/protocol.ts";
import { createLink, type LinkState } from "../src/link/link.ts";
import { createMachine } from "../src/roles/machine.ts";
import { FakeCindy } from "./fake-cindy.ts";

const PROGRAM = `server/target/debug/a3-118${process.platform === "win32" ? ".exe" : ""}`;
const [ADMIN, MAC] = ["a".repeat(40), "m".repeat(40)];
const PORT = 18_400 + (process.pid % 1_000);
const SERVER = `127.0.0.1:${PORT}`;

const NOT_BUILT = !existsSync(PROGRAM) && process.env["CI"] === undefined;

let running: ChildProcess | undefined;

async function start(): Promise<void> {
  const env = { ...process.env, A3_LISTEN: SERVER, A3_ADMIN_TOKEN: ADMIN, A3_MACHINES: `mac=${MAC}` };
  running = spawn(PROGRAM, ["serve"], { env, stdio: "ignore" });
  await expect.poll(async () => (await fetch(`http://${SERVER}/healthz`)).ok, { timeout: 5_000 }).toBe(true);
}

async function stop(): Promise<void> {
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

const say = async (text: string, continues?: string): Promise<string> =>
  (await admin(SayReply, "/v1/admin/say", { machine: "mac", text, ...(continues ? { continues } : {}) })).run;

function network(token: string): Pick<Cindy, "server" | "open" | "read" | "close" | "post"> {
  const lines = new Map<string, { text: string; closed: boolean; stop: AbortController }>();
  const plain = (url: string) => url.replace("https://", "http://");
  const headers = { Authorization: `Bearer ${token}`, "Content-Type": "application/json" };
  return {
    server: () => Promise.resolve(SERVER),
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
  const link = createLink({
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
  return { states, until };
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
  expect(view.state).toMatchObject({ result: { kind: "answered", session: "s-1", answer: "你说了你好" } });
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
  expect(states.at(-1)).toMatchObject({ reason: "口令不对" });
});
