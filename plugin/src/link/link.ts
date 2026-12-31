import { z } from "zod";
import type { Cindy, Reply } from "../cindy/cindy.ts";
import {
  Dropped,
  HandedIn,
  Hello,
  Inputs,
  Knocked,
  Look,
  PROTOCOL,
  Pushed,
  Reply as Told,
  Tidy,
  ResultReply,
  Tickets,
  Work,
  type Catalog,
  type Offer,
  type ProjectState,
  type Prompt,
  type Question,
  type RunResult,
} from "../generated/protocol.ts";
import { parseEvents, type ServerEvent } from "./sse.ts";

export type LinkState =
  | { readonly kind: "unset" }
  | { readonly kind: "connecting"; readonly server: string }
  | { readonly kind: "knocking"; readonly server: string; readonly number: string }
  | { readonly kind: "online"; readonly server: string; readonly machine: string }
  | { readonly kind: "offline"; readonly server: string; readonly reason: string };

export type Delivery =
  { readonly kind: "taken" | "later" } | { readonly kind: "refused" | "incomplete"; readonly reason: string };

export interface Wanted {
  readonly id: string;
  readonly name: string;
  readonly url: string;
}

export interface Heard {
  readonly works: readonly Work[];
  readonly dropped: readonly string[];
  readonly looks: readonly string[];
  readonly replies: readonly Told[];
  readonly tidies: readonly Tidy[];
  readonly open?: readonly string[];
  readonly repos?: readonly Wanted[];
}

export type Answer<T> =
  { readonly ok: true; readonly value: T } | { readonly ok: false; readonly reason: string };

export interface Link {
  readonly state: () => LinkState;
  readonly ready: () => Promise<boolean>;
  readonly answerLimitBytes: () => number;
  readonly next: (waitMs: number) => Promise<Heard>;
  readonly submit: (run: string, result: RunResult) => Promise<Delivery>;
  readonly offer: (run: string, files: readonly Offer[]) => Promise<Answer<Tickets>>;
  readonly check: (run: string) => Promise<Answer<HandedIn>>;
  readonly inputs: (run: string) => Promise<Answer<Inputs>>;
  readonly attach: (run: string, session: string) => Promise<boolean>;
  readonly prompted: (run: string, prompt: Prompt | undefined) => Promise<boolean>;
  readonly question: (run: string, question: Question) => Promise<Answer<ResultReply>>;
  readonly heard: (run: string, number: number) => Promise<boolean>;
  readonly tidied: (run: string) => Promise<boolean>;
  readonly code: (run: string, send: (url: string) => Promise<Reply>) => Promise<Answer<Pushed>>;
  readonly show: (look: string, catalog: Catalog) => Promise<boolean>;
  readonly prepared: (id: string, state: ProjectState) => Promise<boolean>;
}

export interface LinkNeeds {
  readonly version: string;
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

export const AWAY =
  "现在连不上工厂的 Server，多半是在更新，一两分钟就好。东西没有丢，这不算做不了。先等一分钟，再把这一步原样来一次；连上以后，从没做成的那一步接着做";
const OFFLINE = { ok: false, reason: AWAY } as const;
const STOPPING = "stopping";
const PATIENCE_MS = 25_000;
const SILENCE_MS = 45_000;
const NAP_MS = 2_000;
const FIRST_RETRY_MS = 1_000;
const KNOCK_AGAIN_MS = 3_000;
const LONGEST_RETRY_MS = 30_000;
const REST_LIMIT = 1_000_000;
const DEFAULT_ANSWER_LIMIT_BYTES = 100_000;

const Complaint = z.object({ code: z.string(), message: z.string() });
const INCOMPLETE = "missing_files";
const NOTHING: Heard = { works: [], dropped: [], looks: [], replies: [], tidies: [] };

class LinkDown extends Error {}

class NotYet extends Error {
  readonly number: string;

  constructor(number: string) {
    super("等工厂同意");
    this.number = number;
  }
}

export function createLink({ version, cindy, nowMs, sleep, report }: LinkNeeds): Link {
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

  const knock = async (server: string): Promise<void> => {
    const reply = await cindy.post(`https://${server}/v1/knock`, "{}");
    if (reply.kind === "replied" && reply.status === 200) throw new NotYet(read(Knocked, reply.body).number);
  };

  const dial = async (server: string): Promise<void> => {
    become({ kind: "connecting", server });
    const opened = await cindy.open(`https://${server}/v1/work?version=${encodeURIComponent(version)}`);
    switch (opened.kind) {
      case "open":
        line = { server, connection: opened.connection, cursor: 0, rest: "", heardAtMs: nowMs() };
        return;
      case "refused":
        if (opened.status === 401) await knock(server);
        throw new LinkDown(
          opened.status === 401
            ? "工厂不认识这台电脑，可能被移除了。断开再连一次，重新接入"
            : `Server 回了 ${opened.status}`,
        );
      case "unreachable":
        throw new LinkDown(opened.reason);
    }
  };

  const take = (server: string, { event, data }: ServerEvent): Heard => {
    switch (event) {
      case "hello": {
        const hello = read(Hello, data);
        if (hello.protocol !== PROTOCOL) throw new LinkDown("和 Server 的版本对不上，需要更新插件");
        answerLimitBytes = hello.answer_limit_bytes;
        failures = 0;
        become({ kind: "online", server, machine: hello.machine });
        const { open } = hello;
        const links = hello.repos ?? (hello.repo ? [hello.repo] : undefined);
        const repos = links?.map(({ name, path, repo }) => ({
          id: repo ?? name,
          name,
          url: `https://${server}${path}`,
        }));
        return { ...NOTHING, open, ...(repos === undefined ? {} : { repos }) };
      }
      case "work":
        return { ...NOTHING, works: [read(Work, data)] };
      case "dropped":
        return { ...NOTHING, dropped: [read(Dropped, data).run] };
      case "reply":
        return { ...NOTHING, replies: [read(Told, data)] };
      case "tidy":
        return { ...NOTHING, tidies: [read(Tidy, data)] };
      case "look":
        return { ...NOTHING, looks: [read(Look, data).look] };
      default:
        return NOTHING;
    }
  };

  const hear = async (current: Line, waitMs: number): Promise<Heard> => {
    const heard = await cindy.read(current.connection, current.cursor, waitMs);
    if (heard.kind === "lost") throw new LinkDown(heard.reason);
    const { events, rest } = parseEvents(current.rest + heard.text);
    if (rest.length > REST_LIMIT) throw new LinkDown("Server 发来的一条消息太长");
    const heardAtMs = heard.text === "" ? current.heardAtMs : nowMs();
    line = { ...current, cursor: heard.cursor, rest, heardAtMs };
    const parts = events.map((event) => take(current.server, event));
    const hello = parts.findLast((part) => part.open !== undefined);
    if (heard.closed) await fail(current.server, "Server 断开了连接");
    else if (nowMs() - heardAtMs > SILENCE_MS) await fail(current.server, "太久没有收到 Server 的消息");
    return {
      works: parts.flatMap((part) => part.works),
      dropped: parts.flatMap((part) => part.dropped),
      looks: parts.flatMap((part) => part.looks),
      replies: parts.flatMap((part) => part.replies),
      tidies: parts.flatMap((part) => part.tidies),
      ...(hello?.open === undefined ? {} : { open: hello.open }),
      ...(hello?.repos === undefined ? {} : { repos: hello.repos }),
    };
  };

  const ask = async <T extends z.ZodType>(
    path: string,
    body: unknown,
    shape: T,
  ): Promise<Answer<z.infer<T>>> => {
    if (state.kind !== "online") return OFFLINE;
    return understood(await cindy.post(`https://${state.server}/v1/${path}`, JSON.stringify(body)), shape);
  };

  const understood = <T extends z.ZodType>(reply: Reply, shape: T): Answer<z.infer<T>> => {
    if (reply.kind === "unreachable") return OFFLINE;
    if (reply.status === 200) return { ok: true, value: read(shape, reply.body) };
    const failure = Complaint.safeParse(json(reply.body));
    if (failure.success ? failure.data.code === STOPPING : reply.status >= 500) return OFFLINE;
    return { ok: false, reason: failure.success ? failure.data.message : `Server 回了 ${reply.status}` };
  };

  const isOnline = (): boolean => state.kind === "online";

  return {
    state: () => state,
    ready: async () => {
      const untilMs = nowMs() + PATIENCE_MS;
      while (!isOnline() && nowMs() < untilMs) {
        retryAtMs = Math.min(retryAtMs, nowMs() + NAP_MS);
        await sleep(NAP_MS);
      }
      return isOnline();
    },
    answerLimitBytes: () => answerLimitBytes,
    next: async (waitMs) => {
      const server = await cindy.server();
      if (line && line.server !== server) await hangUp();
      if (server === null) {
        if (state.kind !== "unset") become({ kind: "unset" });
        failures = 0;
        retryAtMs = 0;
        await sleep(NAP_MS);
        return NOTHING;
      }
      if ("server" in state && state.server !== server) retryAtMs = 0;
      if (!line && nowMs() < retryAtMs) {
        await sleep(Math.min(NAP_MS, retryAtMs - nowMs()));
        return NOTHING;
      }
      try {
        if (!line) await dial(server);
        return line ? await hear(line, waitMs) : NOTHING;
      } catch (error) {
        if (error instanceof NotYet) {
          failures = 0;
          retryAtMs = nowMs() + KNOCK_AGAIN_MS;
          become({ kind: "knocking", server, number: error.number });
          return NOTHING;
        }
        if (!(error instanceof LinkDown)) throw error;
        await fail(server, error.message);
        return NOTHING;
      }
    },
    submit: async (run, result) => {
      if (state.kind !== "online") return { kind: "later" };
      const reply = await cindy.post(
        `https://${state.server}/v1/runs/${encodeURIComponent(run)}/result`,
        JSON.stringify(result),
      );
      if (reply.kind === "unreachable") return { kind: "later" };
      if (reply.status === 200) {
        read(ResultReply, reply.body);
        return { kind: "taken" };
      }
      if (reply.status < 400 || reply.status >= 500 || [401, 408, 429].includes(reply.status))
        return { kind: "later" };
      const failure = Complaint.safeParse(json(reply.body));
      if (!failure.success) return { kind: "later" };
      const { code, message } = failure.data;
      return { kind: code === INCOMPLETE ? "incomplete" : "refused", reason: message };
    },
    offer: (run, files) => ask(`runs/${encodeURIComponent(run)}/files`, { files }, Tickets),
    check: (run) => ask(`runs/${encodeURIComponent(run)}/files/stored`, {}, HandedIn),
    inputs: (run) => ask(`runs/${encodeURIComponent(run)}/inputs`, {}, Inputs),
    attach: async (run, session) =>
      (await ask(`runs/${encodeURIComponent(run)}/session`, { session }, ResultReply)).ok,
    code: async (run, send) => {
      if (state.kind !== "online") return OFFLINE;
      return understood(
        await send(`https://${state.server}/v1/runs/${encodeURIComponent(run)}/code`),
        Pushed,
      );
    },
    prompted: async (run, prompt) => {
      const body = prompt === undefined ? {} : { prompt };
      return (await ask(`runs/${encodeURIComponent(run)}/prompt`, body, ResultReply)).ok;
    },
    question: (run, question) => ask(`runs/${encodeURIComponent(run)}/question`, question, ResultReply),
    heard: async (run, number) =>
      (await ask(`runs/${encodeURIComponent(run)}/replies/${number}`, {}, ResultReply)).ok,
    tidied: async (run) => (await ask(`runs/${encodeURIComponent(run)}/tidied`, {}, ResultReply)).ok,
    prepared: async (id, project) =>
      (await ask(`project?repo=${encodeURIComponent(id)}`, project, ResultReply)).ok,
    show: async (look, catalog) => (await ask(`looks/${encodeURIComponent(look)}`, catalog, ResultReply)).ok,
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
