import { z } from "zod";
import { CindyError, type Cindy, type HostRun } from "./cindy.ts";

type Request = Readonly<Record<string, unknown>>;
type Call = (request: Request) => Promise<unknown>;

export interface RawCindy {
  readonly fetch: Call;
  readonly network: { readonly read: Call; readonly close: Call };
  readonly tasks: {
    readonly create: Call;
    readonly get: Call;
    readonly send: Call;
    readonly getRun: Call;
    readonly cancel: Call;
    readonly readMessages: Call;
  };
}

export interface RawHost extends RawCindy {
  readonly onHostMessage: (hear: (message: unknown) => void) => void;
  readonly send: Call;
}

export type SameOrigin = (
  path: string,
  init?: { method: string; body: string },
) => Promise<{ readonly ok: boolean; readonly status: number; json: () => Promise<unknown> }>;

const CONNECTION = "server";
const REQUEST_TIMEOUT_MS = 30_000;
const PAGE_SIZE = 100;
const PAGE_LIMIT = 100;

const Trouble = z.object({ ok: z.literal(false), message: z.string(), errorCode: z.string().optional() });
const Connections = z.array(
  z.object({ key: z.string(), connections: z.array(z.object({ host: z.string() })) }),
);
const Stream = z.object({ ok: z.literal(true), status: z.number(), connectionId: z.string().optional() });
const Part = z.object({
  ok: z.literal(true),
  events: z.array(
    z.object({ type: z.string(), data: z.string().optional(), errorCode: z.string().optional() }),
  ),
  nextCursor: z.number(),
  closed: z.boolean().optional(),
  resetRequired: z.boolean().optional(),
});
const Text = z.object({ ok: z.literal(true), status: z.number(), body: z.string() });
const Task = z.object({ taskId: z.string(), revision: z.number() });
const Sent = z.object({ runId: z.string() });
const Run = z.object({
  status: z.enum([
    "queued",
    "running",
    "stopping",
    "reconciling",
    "completed",
    "failed",
    "cancelled",
    "interrupted",
  ]),
  outputMessageId: z.string().optional(),
  error: z.string().optional(),
});
const Page = z.object({
  items: z.array(z.object({ id: z.string(), content: z.unknown() })),
  nextCursor: z.string().nullable(),
});
const Thrown = z.object({ code: z.string(), message: z.string(), retryable: z.boolean().optional() });
const Block = z.object({ type: z.literal("text"), text: z.string() });

const WORTH_ANOTHER_TRY = new Set(["TASK_BUSY", "HOST_NOT_READY"]);

export function realCindy(raw: RawCindy, sameOrigin: SameOrigin): Cindy {
  return {
    server: async () => {
      const response = await sameOrigin("/connections");
      const all = understand(Connections, await response.json(), "连接");
      return all.find((one) => one.key === CONNECTION)?.connections[0]?.host ?? null;
    },
    open: async (url) => {
      const answer = await raw.fetch({ url, as: "stream", timeoutMs: REQUEST_TIMEOUT_MS });
      const trouble = Trouble.safeParse(answer);
      if (trouble.success) return { kind: "unreachable", reason: trouble.data.message };
      const { status, connectionId } = understand(Stream, answer, "打开连接");
      if (status === 200 && connectionId !== undefined) return { kind: "open", connection: connectionId };
      if (connectionId !== undefined) await raw.network.close({ connectionId });
      return { kind: "refused", status };
    },
    read: async (connection, cursor, waitMs) => {
      const answer = await raw.network.read({ connectionId: connection, cursor, waitMs });
      const trouble = Trouble.safeParse(answer);
      if (trouble.success) return { kind: "lost", reason: trouble.data.message };
      const part = understand(Part, answer, "读取连接");
      if (part.resetRequired === true) return { kind: "lost", reason: "漏掉了一段消息" };
      const broken = part.events.find((event) => event.type === "error");
      if (broken) return { kind: "lost", reason: broken.errorCode ?? "连接断开" };
      const text = part.events.map((event) => (event.type === "text" ? (event.data ?? "") : "")).join("");
      return { kind: "text", text, cursor: part.nextCursor, closed: part.closed === true };
    },
    close: async (connection) => {
      await raw.network.close({ connectionId: connection });
    },
    post: async (url, body) => {
      const headers = { "Content-Type": "application/json" };
      const answer = await raw.fetch({ url, method: "POST", headers, body, timeoutMs: REQUEST_TIMEOUT_MS });
      const trouble = Trouble.safeParse(answer);
      if (trouble.success) return { kind: "unreachable", reason: trouble.data.message };
      const reply = understand(Text, answer, "发送");
      return { kind: "replied", status: reply.status, body: reply.body };
    },
    createSession: async (requestKey, title) => {
      const task = await ask(
        raw.tasks.create,
        { requestKey, title, isolatedWorkspace: true, permissionMode: "auto" },
        Task,
        "开会话",
      );
      return { id: task.taskId, revision: task.revision };
    },
    getSession: async (id) => {
      const task = await ask(raw.tasks.get, { taskId: id }, Task, "找会话");
      return { id: task.taskId, revision: task.revision };
    },
    send: async (session, requestKey, text) => {
      const request = { taskId: session.id, expectedRevision: session.revision, requestKey, text };
      return (await ask(raw.tasks.send, request, Sent, "对会话说话")).runId;
    },
    getRun: async (hostRun) => settle(await ask(raw.tasks.getRun, { runId: hostRun }, Run, "看会话进度")),
    cancel: async (hostRun, requestKey) => {
      await ask(raw.tasks.cancel, { runId: hostRun, requestKey }, Run, "让会话停手");
    },
    readMessage: async (session, message) => {
      let after: string | undefined;
      for (let count = 0; count < PAGE_LIMIT; count += 1) {
        const page = await readPage(raw, session, after);
        const found = page.items.find((item) => item.id === message);
        if (found) return plainText(found.content);
        if (page.nextCursor === null) break;
        after = page.nextCursor;
      }
      throw new CindyError("MESSAGE_NOT_FOUND", "会话里找不到最后那条回答", false);
    },
    load: async () => (await sameOrigin("/kv")).json(),
    save: async (value) => {
      const response = await sameOrigin("/kv", { method: "PUT", body: JSON.stringify(value) });
      if (!response.ok) throw new Error(`记录没有存下来，状态 ${response.status}`);
    },
  };
}

function readPage(raw: RawCindy, session: string, after: string | undefined): Promise<z.infer<typeof Page>> {
  const request = { taskId: session, limit: PAGE_SIZE, ...(after === undefined ? {} : { after }) };
  return ask(raw.tasks.readMessages, request, Page, "读会话");
}

async function ask<T extends z.ZodType>(
  call: Call,
  request: Request,
  shape: T,
  doing: string,
): Promise<z.infer<T>> {
  let answer: unknown;
  try {
    answer = await call(request);
  } catch (error) {
    const known = Thrown.safeParse(error);
    if (!known.success) throw new CindyError("UNKNOWN", `${doing}失败：${String(error)}`, true);
    const { code, message, retryable } = known.data;
    throw new CindyError(
      code,
      `${doing}失败：${message}（${code}）`,
      retryable === true || WORTH_ANOTHER_TRY.has(code),
    );
  }
  return understand(shape, answer, doing);
}

function understand<T extends z.ZodType>(shape: T, answer: unknown, doing: string): z.infer<T> {
  const read = shape.safeParse(answer);
  if (read.success) return read.data;
  throw new CindyError("UNREADABLE", `${doing}时读不懂 Cindy 的回答：${z.prettifyError(read.error)}`, false);
}

function settle(run: z.infer<typeof Run>): HostRun {
  switch (run.status) {
    case "queued":
    case "running":
    case "stopping":
    case "reconciling":
      return { kind: "working" };
    case "completed":
      return run.outputMessageId === undefined
        ? { kind: "failed", reason: "会话结束了，但没有留下回答" }
        : { kind: "answered", message: run.outputMessageId };
    case "failed":
      return { kind: "failed", reason: run.error ?? "会话出错停下了" };
    case "cancelled":
      return { kind: "failed", reason: "有人在 Cindy 里停掉了它" };
    case "interrupted":
      return { kind: "failed", reason: "会话被打断了" };
  }
}

export function plainText(content: unknown): string {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) {
    const blocks = content.flatMap((part) => {
      const block = Block.safeParse(part);
      return block.success ? [block.data.text] : [];
    });
    if (blocks.length > 0) return blocks.join("\n");
  }
  const inner = z.object({ content: z.unknown() }).safeParse(content);
  if (inner.success && inner.data.content !== undefined) return plainText(inner.data.content);
  const block = z.object({ text: z.string() }).safeParse(content);
  if (block.success) return block.data.text;
  throw new CindyError("UNREADABLE", "读不懂会话里那条回答的格式", false);
}
