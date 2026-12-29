import { z } from "zod";
import type { Cindy } from "../cindy/cindy.ts";
import { Failure, Hello, PROTOCOL, ResultReply, Work, type RunResult } from "../generated/protocol.ts";
import { parseEvents, type ServerEvent } from "./sse.ts";

export type LinkState =
  | { readonly kind: "unset" }
  | { readonly kind: "connecting"; readonly server: string }
  | { readonly kind: "online"; readonly server: string; readonly machine: string }
  | { readonly kind: "offline"; readonly server: string; readonly reason: string };

export type Delivery = "taken" | "refused" | "later";

export interface Link {
  readonly state: () => LinkState;
  readonly answerLimitBytes: () => number;
  readonly next: (waitMs: number) => Promise<readonly Work[]>;
  readonly submit: (run: string, result: RunResult) => Promise<Delivery>;
}

export interface LinkNeeds {
  readonly cindy: Pick<Cindy, "server" | "open" | "read" | "close" | "post">;
  readonly nowMs: () => number;
  readonly sleep: (ms: number) => Promise<void>;
  readonly report: (state: LinkState) => void;
}

interface Line {
  readonly server: string;
  readonly connection: string;
  readonly cursor: number;
  readonly rest: string;
  readonly heardAtMs: number;
}

const SILENCE_MS = 45_000;
const NAP_MS = 2_000;
const FIRST_RETRY_MS = 1_000;
const LONGEST_RETRY_MS = 30_000;
const REST_LIMIT = 1_000_000;
const DEFAULT_ANSWER_LIMIT_BYTES = 100_000;

class LinkDown extends Error {}

export function createLink({ cindy, nowMs, sleep, report }: LinkNeeds): Link {
  let state: LinkState = { kind: "unset" };
  let line: Line | undefined;
  let failures = 0;
  let retryAtMs = 0;
  let answerLimitBytes = DEFAULT_ANSWER_LIMIT_BYTES;

  const become = (next: LinkState): void => {
    state = next;
    report(next);
  };

  const hangUp = async (): Promise<void> => {
    const old = line;
    line = undefined;
    if (old) await cindy.close(old.connection);
  };

  const fail = async (server: string, reason: string): Promise<void> => {
    await hangUp();
    retryAtMs = nowMs() + Math.min(LONGEST_RETRY_MS, FIRST_RETRY_MS * 2 ** Math.min(failures, 10));
    failures += 1;
    become({ kind: "offline", server, reason });
  };

  const dial = async (server: string): Promise<void> => {
    become({ kind: "connecting", server });
    const opened = await cindy.open(`https://${server}/v1/work`);
    switch (opened.kind) {
      case "open":
        line = { server, connection: opened.connection, cursor: 0, rest: "", heardAtMs: nowMs() };
        return;
      case "refused":
        throw new LinkDown(opened.status === 401 ? "口令不对" : `Server 回了 ${opened.status}`);
      case "unreachable":
        throw new LinkDown(opened.reason);
    }
  };

  const take = (server: string, { event, data }: ServerEvent): readonly Work[] => {
    switch (event) {
      case "hello": {
        const hello = read(Hello, data);
        if (hello.protocol !== PROTOCOL) throw new LinkDown("和 Server 的版本对不上，需要更新插件");
        answerLimitBytes = hello.answer_limit_bytes;
        failures = 0;
        become({ kind: "online", server, machine: hello.machine });
        return [];
      }
      case "work":
        return [read(Work, data)];
      default:
        return [];
    }
  };

  const hear = async (current: Line, waitMs: number): Promise<readonly Work[]> => {
    const heard = await cindy.read(current.connection, current.cursor, waitMs);
    if (heard.kind === "lost") throw new LinkDown(heard.reason);
    const { events, rest } = parseEvents(current.rest + heard.text);
    if (rest.length > REST_LIMIT) throw new LinkDown("Server 发来的一条消息太长");
    const heardAtMs = heard.text === "" ? current.heardAtMs : nowMs();
    line = { ...current, cursor: heard.cursor, rest, heardAtMs };
    const works = events.flatMap((event) => take(current.server, event));
    if (heard.closed) await fail(current.server, "Server 断开了连接");
    else if (nowMs() - heardAtMs > SILENCE_MS) await fail(current.server, "太久没有收到 Server 的消息");
    return works;
  };

  return {
    state: () => state,
    answerLimitBytes: () => answerLimitBytes,
    next: async (waitMs) => {
      const server = await cindy.server();
      if (line && line.server !== server) await hangUp();
      if (server === null) {
        if (state.kind !== "unset") become({ kind: "unset" });
        failures = 0;
        retryAtMs = 0;
        await sleep(NAP_MS);
        return [];
      }
      if ("server" in state && state.server !== server) retryAtMs = 0;
      if (!line && nowMs() < retryAtMs) {
        await sleep(Math.min(NAP_MS, retryAtMs - nowMs()));
        return [];
      }
      try {
        if (!line) await dial(server);
        return line ? await hear(line, waitMs) : [];
      } catch (error) {
        if (!(error instanceof LinkDown)) throw error;
        await fail(server, error.message);
        return [];
      }
    },
    submit: async (run, result) => {
      if (state.kind !== "online") return "later";
      const reply = await cindy.post(
        `https://${state.server}/v1/runs/${encodeURIComponent(run)}/result`,
        JSON.stringify(result),
      );
      if (reply.kind === "unreachable") return "later";
      if (reply.status === 200) {
        read(ResultReply, reply.body);
        return "taken";
      }
      if (reply.status < 400 || reply.status >= 500 || [401, 408, 429].includes(reply.status)) return "later";
      const failure = Failure.safeParse(json(reply.body));
      console.warn(`${run} 的结果没有被收下：${failure.success ? failure.data.message : reply.status}`);
      return failure.success ? "refused" : "later";
    },
  };
}

function read<T extends z.ZodType>(shape: T, text: string): z.infer<T> {
  const parsed = shape.safeParse(json(text));
  if (!parsed.success) throw new LinkDown("读不懂 Server 发来的内容，可能需要更新插件");
  return parsed.data;
}

function json(text: string): unknown {
  try {
    const value: unknown = JSON.parse(text);
    return value;
  } catch {
    return undefined;
  }
}
