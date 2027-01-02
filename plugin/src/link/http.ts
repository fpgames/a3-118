import { z } from "zod";
import type { Cindy, Reply } from "../cindy/cindy.ts";
import {
  Dropped,
  HandedIn,
  Hello,
  Inputs,
  type Knock,
  Knocked,
  Look,
  PluginUpdate,
  PROTOCOL,
  Pushed,
  Renew,
  Reply as Told,
  ResultReply,
  Tidy,
  Tickets,
  Work,
} from "../generated/protocol.ts";
import { parseEvents, type ServerEvent } from "./sse.ts";
import { AWAY, type Answer, type Heard, type Link, type LinkState } from "./link.ts";

export interface LinkNeeds {
  readonly version: string;
  readonly cindy: Pick<
    Cindy,
    "server" | "computer" | "renews" | "open" | "read" | "close" | "post" | "uploadFile"
  >;
  readonly random: () => number;
  readonly nowMs: () => number;
  readonly sleep: (ms: number) => Promise<void>;
  readonly report: (state: LinkState) => void;
}

interface Line {
  readonly server: string;
  readonly connection: string;
  readonly renews: boolean;
  readonly cursor: number;
  readonly rest: string;
  readonly heardAtMs: number;
}

const OFFLINE = { ok: false, reason: AWAY } as const;
const STOPPING = "stopping";
const PATIENCE_MS = 25_000;
const SILENCE_MS = 45_000;
const NAP_MS = 2_000;
const FIRST_RETRY_MS = 1_000;
const KNOCK_AGAIN_MS = 3_000;
const NAME_AGAIN_MS = 60_000;
const LONGEST_RETRY_MS = 30_000;
const LONGEST_QUIET_MS = 10 * 60_000;
const REST_LIMIT = 1_000_000;
const DEFAULT_ANSWER_LIMIT_BYTES = 100_000;

const Complaint = z.object({ code: z.string(), message: z.string() });
const INCOMPLETE = "missing_files";
const NOTHING: Heard = { works: [], dropped: [], looks: [], replies: [], remarks: [], tidies: [] };

class LinkDown extends Error {
  readonly minimum: string | undefined;
  constructor(message: string, minimum?: string) {
    super(message);
    this.minimum = minimum;
  }
}

class Outdated extends LinkDown {}

class NotYet extends Error {
  readonly number: string;

  constructor(number: string) {
    super("等工厂同意");
    this.number = number;
  }
}

export function createHttpLink({ version, cindy, nowMs, sleep, report, random }: LinkNeeds): Link {
  let state: LinkState = { kind: "unset" };
  let line: Line | undefined;
  let held: string | undefined;
  let failures = 0;
  let retryAtMs = 0;
  let computer: string | undefined;
  let nameAtMs = 0;
  let quietMs = 0;
  let answerLimitBytes = DEFAULT_ANSWER_LIMIT_BYTES;

  const become = (next: LinkState): void => {
    state = next;
    report(next);
  };

  const letGo = async (): Promise<void> => {
    const old = held;
    held = undefined;
    if (old !== undefined) await cindy.close(old);
  };

  const hangUp = async (): Promise<void> => {
    const old = line;
    line = undefined;
    if (old) await cindy.close(old.connection);
    await letGo();
  };

  const drop = async (): Promise<void> => {
    if (!line?.renews || held !== undefined) {
      const old = line;
      line = undefined;
      if (old) await cindy.close(old.connection);
      return;
    }
    held = line.connection;
    line = undefined;
  };

  const fail = async (server: string, reason: string, minimum?: string): Promise<void> => {
    await drop();
    const ceiling = Math.min(LONGEST_RETRY_MS, FIRST_RETRY_MS * 2 ** Math.min(failures, 10));
    retryAtMs = nowMs() + Math.ceil((ceiling / 2) * (1 + random()));
    failures += 1;
    become({ kind: "offline", server, reason, ...(minimum ? { minimum } : {}) });
  };

  const knock = async (server: string): Promise<void> => {
    if (nowMs() >= nameAtMs) {
      computer = (await cindy.computer()) ?? computer;
      nameAtMs = nowMs() + NAME_AGAIN_MS;
    }
    const about: Knock = computer === undefined ? {} : { name: computer };
    const reply = await cindy.post(`https://${server}/v1/knock`, JSON.stringify(about));
    if (reply.kind === "replied" && reply.status === 200) throw new NotYet(read(Knocked, reply.body).number);
  };

  const stepAside = async (server: string): Promise<void> => {
    await hangUp();
    retryAtMs = nowMs() + Math.min(quietMs, LONGEST_QUIET_MS);
    quietMs = 0;
    become({ kind: "renewing", server });
  };

  const dial = async (server: string): Promise<void> => {
    become({ kind: "connecting", server });
    const renews = await cindy.renews();
    const about = `version=${encodeURIComponent(version)}${renews ? "&renews=1" : ""}`;
    const opened = await cindy.open(`https://${server}/v1/work?${about}`);
    switch (opened.kind) {
      case "open":
        line = {
          server,
          connection: opened.connection,
          renews,
          cursor: 0,
          rest: "",
          heardAtMs: nowMs(),
        };
        return;
      case "refused":
        if (opened.status === 401) await knock(server);
        if (opened.status === 503) failures = Math.max(1, failures);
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
      case "plugin_update": {
        const notice = PluginUpdate.safeParse(json(data));
        if (!notice.success) return NOTHING;
        const { minimum, required } = notice.data;
        if (
          minimum !== "" &&
          (!/^(?:0|[1-9]\d{0,9})(?:\.(?:0|[1-9]\d{0,9})){2}$/u.test(minimum) ||
            minimum.split(".").some((part) => Number(part) > 4294967295))
        )
          return NOTHING;
        if (required && minimum) throw new Outdated("当前插件版本过低，暂时无法接单", minimum);
        if (state.kind === "online")
          become({ kind: "online", server, machine: state.machine, ...(minimum ? { minimum } : {}) });
        return NOTHING;
      }
      case "hello": {
        const hello = read(Hello, data);
        if (hello.protocol !== PROTOCOL) throw new Outdated("和 Server 的版本对不上，需要更新插件");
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
      case "remark":
        return { ...NOTHING, remarks: [read(Told, data)] };
      case "tidy":
        return { ...NOTHING, tidies: [read(Tidy, data)] };
      case "probe": {
        const token = json(data);
        if (state.kind === "online" && typeof token === "string" && /^[a-z0-9]{1,128}$/.test(token))
          void cindy.post(`https://${server}/v1/probes/${token}`, "{}").catch(() => undefined);
        return NOTHING;
      }
      case "renew":
        quietMs = read(Renew, data).quiet_ms;
        return NOTHING;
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
    if (hello) await letGo();
    if (quietMs > 0) await stepAside(current.server);
    else if (heard.closed) await fail(current.server, "Server 断开了连接");
    else if (nowMs() - heardAtMs > SILENCE_MS) await fail(current.server, "太久没有收到 Server 的消息");
    return {
      works: parts.flatMap((part) => part.works),
      dropped: parts.flatMap((part) => part.dropped),
      replies: parts.flatMap((part) => part.replies),
      remarks: parts.flatMap((part) => part.remarks),
      tidies: parts.flatMap((part) => part.tidies),
      looks: parts.flatMap((part) => part.looks),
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
    if (!failure.success)
      return reply.status >= 500 ? OFFLINE : { ok: false, reason: `Server 回了 ${reply.status}` };
    if (failure.data.code === STOPPING || (reply.status === 503 && failure.data.code === "full"))
      return OFFLINE;
    return { ok: false, reason: failure.data.message };
  };

  const isOnline = (): boolean => state.kind === "online";

  return {
    state: () => state,
    ready: async () => {
      const untilMs = nowMs() + PATIENCE_MS;
      while (!isOnline() && nowMs() < untilMs) {
        if (state.kind !== "renewing") retryAtMs = Math.min(retryAtMs, nowMs() + NAP_MS);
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
        await letGo();
        await sleep(NAP_MS);
        return NOTHING;
      }
      if ("server" in state && state.server !== server) retryAtMs = 0;
      if (!line && nowMs() < retryAtMs) {
        if (held !== undefined) await cindy.read(held, 0, 0);
        await sleep(Math.min(NAP_MS, retryAtMs - nowMs()));
        return NOTHING;
      }
      try {
        if (!line) await dial(server);
        return line ? await hear(line, waitMs) : NOTHING;
      } catch (error) {
        if (error instanceof NotYet) {
          await letGo();
          failures = 0;
          retryAtMs = nowMs() + KNOCK_AGAIN_MS;
          become({ kind: "knocking", server, number: error.number });
          return NOTHING;
        }
        if (!(error instanceof LinkDown)) throw error;
        if (error instanceof Outdated) await hangUp();
        await fail(server, error.message, error.minimum);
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
    code: async (run, call, session, ticket) => {
      if (state.kind !== "online") return OFFLINE;
      return understood(
        await cindy.uploadFile(call, {
          url: `https://${state.server}/v1/runs/${encodeURIComponent(run)}/code`,
          ticket,
          field: "code",
          about: { session },
        }),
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
    nudged: async (run, number) =>
      (await ask(`runs/${encodeURIComponent(run)}/remarks/${number}`, {}, ResultReply)).ok,
    tidied: async (run) => (await ask(`runs/${encodeURIComponent(run)}/tidied`, {}, ResultReply)).ok,
    prepared: async (id, project) =>
      (await ask(`project?repo=${encodeURIComponent(id)}`, project, ResultReply)).ok,
    show: async (look, catalog) => (await ask(`looks/${encodeURIComponent(look)}`, catalog, ResultReply)).ok,
  };
}

function read<T extends z.ZodType>(shape: T, text: string): z.infer<T> {
  const parsed = shape.safeParse(json(text));
  if (!parsed.success) throw new Outdated("读不懂 Server 发来的内容，可能需要更新插件");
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
