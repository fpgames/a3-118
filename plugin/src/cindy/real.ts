import { z } from "zod";
import {
  Permission,
  type Engine,
  type Fast,
  type Favorite,
  type Model,
  type PromptKind,
} from "../generated/protocol.ts";
import {
  CindyError,
  type Cindy,
  type Entry,
  type HostRun,
  type Listing,
  type Preferences,
  type Runtime,
} from "./cindy.ts";

type Request = Readonly<Record<string, unknown>>;
type Call = (request: Request) => Promise<unknown>;

export interface RawCindy {
  readonly fetch: Call;
  readonly request: Call;
  readonly fs: Call;
  readonly network: { readonly read: Call; readonly close: Call };
  readonly tasks: {
    readonly capabilities?: () => unknown;
    readonly create: Call;
    readonly get: Call;
    readonly send: Call;
    readonly getRun: Call;
    readonly cancel: Call;
    readonly archive?: Call;
    readonly readMessages: Call;
    readonly setModel: Call;
    readonly getTeam: Call;
  };
  readonly targets: { readonly send: Call; readonly resolve: Call; readonly cancel?: Call };
  readonly host: {
    readonly capabilities?: () => unknown;
    readonly call: (server: string, tool: string, args: Request) => Promise<unknown>;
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
const SAVE_TIMEOUT_MS = 300_000;
const WAITING = "needs-interaction";
const PROMPTS: Readonly<Record<string, PromptKind>> = {
  等待权限确认: "approval",
  等待用户回答: "question",
  等待计划确认: "plan",
};
const PAGE_SIZE = 100;
const NO_ROUTE = "ROUTE_UNAVAILABLE";
const CLONE_FAILED = "Could not clone repository";
const NEEDS_GIT = "先看这台电脑装了 Git 没有，PATH 里找不找得到它。改好后重启 Cindy";
const PAGE_LIMIT = 100;
const COPIES = ["runs-0.json", "runs-1.json"] as const;

const Trouble = z.object({ ok: z.literal(false), message: z.string(), errorCode: z.string().optional() });
const Connections = z.array(
  z.object({ key: z.string(), connections: z.array(z.object({ host: z.string() })) }),
);
const Stream = z.object({ ok: z.literal(true), status: z.number(), connectionId: z.string().optional() });
const About = z.object({ context: z.object({ region: z.string() }) });
const Standing = z.object({
  phase: z.string(),
  active: z.boolean().optional(),
  current_action_summary: z.string().nullish(),
});
const OnDisk = z.object({
  ok: z.literal(true),
  status: z.number(),
  file: z.object({ file_name: z.string(), bytes: z.number() }).optional(),
});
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
const Steered = z.object({ delivery: z.enum(["queue", "steer"]) });
const Sent = z.object({ runId: z.string() });
const Route = z.object({
  agentKind: z.string(),
  providerId: z.string(),
  model: z.string(),
  agentDeviceId: z.string().nullish(),
});
const Configured = z.object({ resolvedConfig: Route });
const Changed = z.object({ task: Task });
const Team = z.object({
  waitingForUser: z.boolean().catch(false),
  workers: z.array(
    z.object({
      session_id: z.string(),
      agent_kind: z.string(),
      model: z.string(),
      providerId: z.string().nullish(),
      status: z.string(),
      waitingForUser: z.boolean().catch(false),
    }),
  ),
});
const Greeted = z.object({ taskId: z.string(), worktreeBaseStaleReason: z.string().nullish() });
const Made = z.object({ project_path: z.string() });
const Projects = z.object({
  projects: z.array(
    z.object({
      working_dir: z.string(),
      alias: z.string().nullish(),
      hidden: z.boolean().catch(false),
      exists: z.boolean().catch(true),
    }),
  ),
});
const Told = z.object({ content: z.array(z.object({ text: z.string() })) });
const Refused = z.object({ ok: z.literal(false), data: z.object({ hint: z.string() }) });
const Optional = z.string().nullish().catch(undefined);
const Listed = z.object({
  id: z.string(),
  name: z.string(),
  agent: z.string(),
  providerId: z.string(),
  providerName: z.string(),
  description: Optional,
  efforts: z.array(z.string()).catch([]),
  effortDisplayNames: z.record(z.string(), z.string()).catch({}),
  defaultEffort: Optional,
  supportsFastMode: z.boolean().catch(false),
  supportsUltrafastMode: z.boolean().catch(false),
  harnessName: Optional,
  visible: z.boolean().catch(true),
});
const Models = z.object({
  ok: z.literal(true),
  models: z.array(z.unknown()),
  locations: z.array(z.object({ agentDeviceId: z.string(), name: z.string() })).catch([]),
  modelGroups: z.array(z.object({ id: z.string(), name: z.string() })).catch([]),
});
const SELF = "local";
const NAMELESS = "Local";
const Devices = z.object({
  devices: z.array(z.object({ deviceId: z.string(), deviceName: z.string() })),
});
const Liked = z.object({
  providerId: z.string(),
  modelId: z.string(),
  agent: z.string(),
  effort: Optional,
  fast: z.union([z.boolean(), z.literal("ultrafast")]).catch(false),
});
const Likes = z.object({
  favorites: z.array(z.unknown()).catch([]),
  recents: z.array(z.unknown()).catch([]),
});
const Run = z.object({
  taskId: z.string().optional(),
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
  items: z.array(z.object({ id: z.string(), role: z.string().optional(), content: z.unknown() })),
  nextCursor: z.string().nullable(),
});
const Unwritten = z.object({ ok: z.literal(false), message: z.string(), errorCode: z.string().optional() });
const Written = z.union([z.object({ ok: z.literal(true) }), Unwritten]);
const Reading = z.union([z.object({ ok: z.literal(true), content: z.string() }), Unwritten]);
const Copy = z.object({ turn: z.number(), value: z.record(z.string(), z.unknown()) });
const Thrown = z.object({ code: z.string(), message: z.string(), retryable: z.boolean().optional() });
const Block = z.object({ type: z.literal("text"), text: z.string() });

const WORTH_ANOTHER_TRY = new Set(["TASK_BUSY", "HOST_NOT_READY"]);
const Renewable = z.object({ features: z.object({ "plugin.selfUpdate": z.literal(true) }) });
const Leaving = z.object({ ok: z.literal(true), status: z.literal("updating") });
const Asking = z.object({ ok: z.literal(false), errorCode: z.literal("CONSENT_REQUIRED") });
const LOOK_LIMIT_MS = 10_000;
const GREETING = "这是工厂开的会话，活马上发过来。先什么都不用做，只回一个字：好";
const REASON_LIMIT = 600;
const ENGINES: Readonly<Record<string, Engine>> = {
  "claude-code": "claude_code",
  cc: "claude_code",
  codex: "codex",
  pi: "pi",
  acp: "acp",
};
const KINDS: Readonly<Record<Engine, string>> = { claude_code: "cc", codex: "codex", pi: "pi", acp: "acp" };

export function realCindy(raw: RawCindy, sameOrigin: SameOrigin): Cindy {
  const book = notebook(raw, sameOrigin);
  const canChoosePermission = async (): Promise<boolean> => {
    const supported = z.object({ createPermissionMode: z.literal(true) });
    try {
      return supported.safeParse(await raw.tasks.capabilities?.()).success;
    } catch {
      return false;
    }
  };
  return {
    server: async () => {
      const response = await sameOrigin("/connections");
      const all = understand(Connections, await response.json(), "连接");
      return all.find((one) => one.key === CONNECTION)?.connections[0]?.host ?? null;
    },
    computer: async () => {
      try {
        const { devices } = await helper(raw, "host_devices", {}, Devices, "看电脑名");
        return devices.find(({ deviceId, deviceName }) => deviceId === SELF && deviceName !== NAMELESS)
          ?.deviceName;
      } catch {
        return undefined;
      }
    },
    renews: async () => {
      try {
        return Renewable.safeParse(await raw.host.capabilities?.()).success;
      } catch {
        return false;
      }
    },
    renew: async () => {
      try {
        const answer = await raw.request({ kind: "self-update" });
        if (Leaving.safeParse(answer).success) return "leaving";
        return Asking.safeParse(answer).success ? "asks" : "stays";
      } catch {
        return "stays";
      }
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
    saveFile: async (callId, url, token, filename) => {
      const saving = { as: "file", saveTo: { token, filename }, timeoutMs: SAVE_TIMEOUT_MS };
      const answer = await raw.fetch({ url, callId, ...saving });
      const trouble = Trouble.safeParse(answer);
      if (trouble.success) return { kind: "failed", reason: trouble.data.message };
      const { status, file } = understand(OnDisk, answer, "存文件");
      if (!file) return { kind: "failed", reason: `存储回了 ${status}` };
      return { kind: "saved", name: file.file_name, bytes: file.bytes };
    },
    uploadFile: async (callId, { url, ticket, field, about }) => {
      const uploadDir = { token: ticket, fields: about, fileField: field };
      const answer = await raw.fetch({ url, callId, method: "POST", uploadDir, timeoutMs: SAVE_TIMEOUT_MS });
      const trouble = Trouble.safeParse(answer);
      if (trouble.success) return { kind: "unreachable", reason: trouble.data.message };
      const reply = understand(Text, answer, "传代码");
      return { kind: "replied", status: reply.status, body: reply.body };
    },
    models: async (device) => {
      const query = device === undefined ? "" : `?agent_device_id=${encodeURIComponent(device)}`;
      const [catalog, canChoose] = await Promise.all([
        inTime(look(sameOrigin, `/agent-models${query}`)),
        inTime(canChoosePermission()),
      ]);
      return listing(catalog, canChoose === true);
    },
    preferences: async () => preferences(await inTime(look(sameOrigin, "/model-preferences"))),
    hasProject: async (project) => {
      const target = { kind: "project", id: project };
      try {
        await ask(raw.targets.resolve, { target }, z.unknown(), "找项目");
        return true;
      } catch (error) {
        if (error instanceof CindyError && error.code === "TARGET_UNAVAILABLE") return false;
        throw error;
      }
    },
    cloneProject: async (url, name) => {
      const { projects } = await helper(raw, "list_projects", {}, Projects, "看项目");
      const made = projects.find((one) => one.alias === name && one.exists && !one.hidden);
      if (made) return made.working_dir;
      const request = { repository_url: url, name };
      try {
        return (await helper(raw, "create_project", request, Made, "拉项目")).project_path;
      } catch (error) {
        if (!(error instanceof CindyError) || !error.message.includes(CLONE_FAILED)) throw error;
        throw new CindyError(error.code, `${error.message} ${NEEDS_GIT}`, error.retryable);
      }
    },
    hideProject: async (project) => {
      await helper(raw, "remove_project", { working_dir: project }, z.unknown(), "移走旧项目");
    },
    createSession: async (requestKey, title, model, place) => {
      const route = model === undefined ? {} : { route: routeOf(model) };
      const canChoose = await canChoosePermission();
      if (place?.permission && !canChoose) {
        throw new CindyError("TOO_OLD", "这台电脑的 Cindy 不能选择会话权限，请先更新 Cindy", false);
      }
      const permissionMode = place?.permission ?? (place?.review === true ? "ask" : "auto");
      const access = canChoose ? { permissionMode } : {};
      if (place) {
        const target = { kind: "project", id: place.project };
        const apart = { useWorktree: true, baseRef: `origin/${place.branch}` };
        const greeting = {
          requestKey,
          title,
          text: GREETING,
          ...access,
        };
        const request = { target, ...greeting, ...apart, ...route };
        const { taskId, worktreeBaseStaleReason } = await ask(
          raw.targets.send,
          request,
          Greeted,
          "在项目里开会话",
        );
        if (place.review === true && worktreeBaseStaleReason) {
          throw new CindyError("STALE_REVIEW", "更新评审主线失败，请检查连接后重试", false);
        }
        const task = await ask(raw.tasks.get, { taskId }, Task, "找会话");
        return { id: task.taskId, revision: task.revision };
      }
      const request = { requestKey, title, isolatedWorkspace: true, ...access, ...route };
      const task = await ask(raw.tasks.create, request, Task, "开会话");
      return { id: task.taskId, revision: task.revision };
    },
    setModel: async ({ id, revision }, model) => {
      const request = { taskId: id, expectedRevision: revision, route: routeOf(model) };
      const { task } = await ask(raw.tasks.setModel, request, Changed, "换模型");
      return { id: task.taskId, revision: task.revision };
    },
    runtimeOf: async (session) => {
      const { resolvedConfig } = await ask(raw.tasks.get, { taskId: session }, Configured, "找会话");
      const { agentKind, providerId, model, agentDeviceId } = resolvedConfig;
      return runtime(agentKind, providerId, model, agentDeviceId ?? undefined);
    },
    workers: async (session) => {
      const request = { taskId: session, includeArchived: true };
      const { workers } = await ask(raw.tasks.getTeam, request, Team, "看协同");
      return workers.map((worker) => ({
        session: worker.session_id,
        runtime: runtime(worker.agent_kind, worker.providerId ?? "", worker.model),
        broken: worker.status === "error",
      }));
    },
    isBusy: async (session) => {
      const about = { session_id: session };
      return (await helper(raw, "get_session_runtime", about, Standing, "看会话忙不忙")).active === true;
    },
    prompt: async (session) => {
      const { workers } = await ask(raw.tasks.getTeam, { taskId: session }, Team, "看协同");
      const held = workers.filter((worker) => worker.waitingForUser).map((worker) => worker.session_id);
      for (const one of [session, ...held]) {
        const about = { session_id: one };
        const seen = await helper(raw, "get_session_runtime", about, Standing, "看会话在等什么");
        if (seen.phase !== WAITING) continue;
        const { context } = await ask(raw.request, { kind: "app-context" }, About, "看是哪个版本的 Cindy");
        const app = context.region === "cn" ? "cindycn" : "cindy";
        return { session: one, what: PROMPTS[seen.current_action_summary ?? ""] ?? "other", app };
      }
      return undefined;
    },
    getSession: async (id) => {
      const task = await ask(raw.tasks.get, { taskId: id }, Task, "找会话");
      return { id: task.taskId, revision: task.revision };
    },
    send: async (session, requestKey, text) => {
      const request = { taskId: session.id, expectedRevision: session.revision, requestKey, text };
      return (await ask(raw.tasks.send, request, Sent, "对会话说话")).runId;
    },
    steer: async (session, requestKey, text) => {
      const request = { target: { kind: "task", id: session }, requestKey, text, delivery: "steer" };
      const { delivery } = await ask(raw.targets.send, request, Steered, "插一句话");
      if (delivery === "queue" && raw.targets.cancel)
        await ask(raw.targets.cancel, { requestKey }, z.unknown(), "收回没赶上的话");
    },
    getRun: async (hostRun) => {
      const run = await ask(raw.tasks.getRun, { runId: hostRun }, Run, "看会话进度");
      if (run.status !== "failed" || run.error !== undefined || run.taskId === undefined) return settle(run);
      return settle({ ...run, error: await lastError(raw, run.taskId) });
    },
    cancel: async (hostRun, requestKey) => {
      await ask(raw.tasks.cancel, { runId: hostRun, requestKey }, Run, "让会话停手");
    },
    archive: async (session) => {
      const { archive } = raw.tasks;
      if (!archive) throw new CindyError("TOO_OLD", "这个版本的 Cindy 不能归档会话，更新后才清得掉", false);
      const { workers } = await ask(raw.tasks.getTeam, { taskId: session }, Team, "看协同");
      const team = workers.map((worker) => worker.session_id);
      if (team.length > 0)
        await helper(raw, "archive_sessions", { session_ids: team }, z.unknown(), "归档协同会话");
      await ask(archive, { taskId: session }, z.unknown(), "归档会话");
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
    load: () => book.load(),
    save: (value) => book.save(value),
  };
}

async function helper<T extends z.ZodType>(
  raw: RawCindy,
  tool: string,
  args: Request,
  shape: T,
  doing: string,
): Promise<z.infer<T>> {
  const call = (request: Request) => raw.host.call("cindy_helper", tool, request);
  const { content } = await ask(call, args, Told, doing);
  let answer: unknown;
  try {
    answer = JSON.parse(content.map(({ text }) => text).join(""));
  } catch {
    throw new CindyError("UNREADABLE", `${doing}时读不懂 Cindy 的回答`, false);
  }
  const refused = Refused.safeParse(answer);
  if (refused.success) throw new CindyError("REFUSED", `${doing}失败：${refused.data.data.hint}`, true);
  return understand(shape, answer, doing);
}

function notebook(raw: RawCindy, sameOrigin: SameOrigin): Pick<Cindy, "load" | "save"> {
  let turn = 0;
  const read = async (path: string): Promise<z.infer<typeof Copy> | "none" | "broken"> => {
    const found = Reading.parse(await raw.fs({ op: "read", root: "data", path }));
    if (found.ok) return copy(found.content) ?? "broken";
    if (found.errorCode === "NOT_FOUND") return "none";
    throw new Error(`记录读不出来。${found.message}`);
  };
  return {
    load: async () => {
      const copies = [await read(COPIES[0]), await read(COPIES[1])];
      if (copies.every((one) => one === "none")) return (await sameOrigin("/kv")).json();
      const whole = copies.filter((one) => typeof one !== "string");
      const latest = whole.toSorted((one, other) => other.turn - one.turn)[0];
      turn = latest?.turn ?? 0;
      return latest?.value ?? {};
    },
    save: async (value) => {
      const next = turn + 1;
      const content = JSON.stringify({ turn: next, value });
      const path = COPIES[next % 2 === 0 ? 0 : 1];
      const written = Written.parse(await raw.fs({ op: "write", root: "data", path, content }));
      if (!written.ok) throw new Error(`记录没有存下来。${written.message}`);
      turn = next;
    },
  };
}

function copy(text: string): z.infer<typeof Copy> | undefined {
  try {
    return Copy.safeParse(JSON.parse(text)).data;
  } catch {
    return undefined;
  }
}

async function look(sameOrigin: SameOrigin, path: string): Promise<unknown> {
  try {
    return await (await sameOrigin(path)).json();
  } catch {
    return undefined;
  }
}

function inTime(looking: Promise<unknown>): Promise<unknown> {
  const late = new Promise<undefined>((done) => {
    setTimeout(done, LOOK_LIMIT_MS, undefined);
  });
  return Promise.race([looking, late]);
}

function listing(answer: unknown, canChoose: boolean): Listing {
  const read = Models.safeParse(answer);
  if (!read.success) {
    const trouble = Trouble.safeParse(answer);
    const away = trouble.success && trouble.data.errorCode === "NOT_AVAILABLE";
    return { kind: "closed", reason: away ? "不在线，或者没开远程控制" : "Cindy 没有给出模型清单" };
  }
  const { models, locations, modelGroups } = read.data;
  const entries = models.flatMap((model): Entry[] => {
    const one = Listed.safeParse(model);
    const engine = one.success ? ENGINES[one.data.agent] : undefined;
    if (!one.success || engine === undefined) return [];
    const { id, name, providerId, providerName, description, efforts, defaultEffort, visible } = one.data;
    const { effortDisplayNames, harnessName, supportsFastMode, supportsUltrafastMode } = one.data;
    const speeds: readonly Fast[] = [
      ...(supportsFastMode ? (["on"] as const) : []),
      ...(supportsUltrafastMode ? (["ultra"] as const) : []),
    ];
    return [
      {
        id,
        name,
        engine,
        engineName: harnessName ?? undefined,
        ...(canChoose && engine === "acp" ? {} : { permissions: canChoose ? Permission.options : [] }),
        provider: providerId,
        providerName,
        about: description ?? "",
        efforts,
        effortNames: effortDisplayNames,
        usualEffort: defaultEffort ?? undefined,
        speeds,
        shown: visible,
      },
    ];
  });
  return {
    kind: "open",
    entries,
    locations: locations.map(({ agentDeviceId, name }) => ({ device: agentDeviceId, name })),
    groups: modelGroups,
  };
}

function preferences(answer: unknown): Preferences {
  const read = Likes.safeParse(answer);
  if (!read.success) return { favorites: [], recents: [] };
  const all = (items: readonly unknown[]): readonly Favorite[] =>
    items.flatMap((item): Favorite[] => {
      const one = Liked.safeParse(item);
      const engine = one.success ? ENGINES[one.data.agent] : undefined;
      if (!one.success || engine === undefined) return [];
      const { providerId, modelId, effort, fast } = one.data;
      const speed: Fast = fast === "ultrafast" ? "ultra" : fast ? "on" : "off";
      const chosen = typeof effort === "string" && effort !== "" ? { effort } : {};
      return [{ provider: providerId, model: modelId, engine, fast: speed, ...chosen }];
    });
  return { favorites: all(read.data.favorites), recents: all(read.data.recents) };
}

function routeOf({ engine, provider, model, effort, fast, device, group }: Model): Request {
  return {
    agentKind: KINDS[engine],
    providerId: provider,
    model,
    effort,
    fastMode: fast === "ultra" ? "ultrafast" : fast === "on",
    ...(typeof device === "string" ? { agentDeviceId: device } : {}),
    ...(typeof group === "string" ? { modelGroup: group } : {}),
  };
}

function runtime(kind: string, provider: string, model: string, device?: string): Runtime {
  const engine = ENGINES[kind];
  if (engine === undefined) throw new CindyError("UNREADABLE", `不认识 ${kind} 这种引擎`, false);
  return { engine, provider, model, ...(device === undefined ? {} : { device }) };
}

async function lastError(raw: RawCindy, session: string): Promise<string | undefined> {
  let [after, found]: [string | undefined, string | undefined] = [undefined, undefined];
  for (let count = 0; count < PAGE_LIMIT; count += 1) {
    const page = await readPage(raw, session, after);
    for (const { role, content } of page.items) if (role === "error") found = explain(content);
    if (page.nextCursor === null) break;
    after = page.nextCursor;
  }
  return found;
}

export function explain(content: unknown): string | undefined {
  const holder = z.object({ message: z.string() }).safeParse(content);
  if (!holder.success) return undefined;
  let text = holder.data.message;
  for (let depth = 0; depth < 5; depth += 1) {
    const inner = innerMessage(text);
    if (inner === undefined) break;
    text = inner;
  }
  return text.trim().slice(0, REASON_LIMIT);
}

function innerMessage(text: string): string | undefined {
  const start = text.indexOf("{");
  if (start < 0) return undefined;
  const Holder = z.object({ error: z.object({ message: z.string() }) });
  try {
    const read = Holder.safeParse(JSON.parse(text.slice(start)));
    return read.success ? read.data.error.message : undefined;
  } catch {
    return undefined;
  }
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
    const gone = /^(.*?) not available for (?:codex|claude-code|cc|pi|acp)\b/su.exec(String(error))?.[0];
    if (!known.success && gone !== undefined) throw new CindyError(NO_ROUTE, `${doing}失败：${gone}`, false);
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
      return { kind: "working", queued: true };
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
