import { z } from "zod";
import {
  AppDraft,
  Binding,
  Catalog,
  Choices,
  EventView,
  HouseView,
  InstallCode,
  InstallView,
  KnockView,
  MachineView,
  Me,
  OrderView,
  Preview,
  ProjectView,
  Proposal,
  ResultReply,
  Shop,
  SkillText,
  Workshop,
  type Chosen,
  type Command,
  type CommandOrder,
  type DraftApp,
  type ExistingApp,
  type FilesChoice,
  type GiveMachine,
  type JoinMachine,
  type PlaceOrder,
  type SavePipeline,
  type ReviewPolicy,
  type Sessions,
  type Tuning,
} from "../generated/protocol.ts";

export type Answer<T> =
  | { readonly kind: "ok"; readonly value: T }
  | { readonly kind: "outside" }
  | { readonly kind: "failed"; readonly reason: string };

export interface Api {
  readonly install: () => Promise<Answer<InstallView>>;
  readonly enter: (code: string) => Promise<Answer<ResultReply>>;
  readonly reuse: () => Promise<Answer<ResultReply>>;
  readonly adopt: (app: ExistingApp) => Promise<Answer<ResultReply>>;
  readonly crown: () => Promise<Answer<ResultReply>>;
  readonly draft: (app: DraftApp) => Promise<Answer<AppDraft>>;
  readonly house: () => Promise<Answer<HouseView>>;
  readonly files: (choice: FilesChoice) => Promise<Answer<ResultReply>>;
  readonly trust: (hosts: readonly string[]) => Promise<Answer<ResultReply>>;
  readonly bind: (code?: string) => Promise<Answer<Binding>>;
  readonly confirm: (code: string) => Promise<Answer<ResultReply>>;
  readonly reset: (word: string, code: string) => Promise<Answer<InstallCode>>;
  readonly projects: () => Promise<Answer<ProjectView[]>>;
  readonly choices: () => Promise<Answer<Choices>>;
  readonly preview: (repo: string) => Promise<Answer<Preview>>;
  readonly add: (repo: string, machines: readonly GiveMachine[]) => Promise<Answer<ResultReply>>;
  readonly shut: (repo: string) => Promise<Answer<ResultReply>>;
  readonly give: (repo: string, machines: readonly GiveMachine[]) => Promise<Answer<ResultReply>>;
  readonly topology: (signal: AbortSignal) => Promise<Answer<MachineView[]>>;
  readonly everyMachine: () => Promise<Answer<MachineView[]>>;
  readonly check: (machine: string) => Promise<Answer<ResultReply>>;
  readonly me: () => Promise<Answer<Me>>;
  readonly shop: () => Promise<Answer<Shop>>;
  readonly orders: () => Promise<Answer<OrderView[]>>;
  readonly order: (number: number) => Promise<Answer<OrderView>>;
  readonly events: (number: number) => Promise<Answer<EventView[]>>;
  readonly place: (order: PlaceOrder) => Promise<Answer<OrderView>>;
  readonly command: (number: number, key: string, command: Command) => Promise<Answer<OrderView>>;
  readonly machines: () => Promise<Answer<MachineView[]>>;
  readonly knocks: () => Promise<Answer<KnockView[]>>;
  readonly listenAgain: () => Promise<Answer<KnockView[]>>;
  readonly admit: (number: string, machine: string) => Promise<Answer<ResultReply>>;
  readonly turnAway: (number: string) => Promise<Answer<ResultReply>>;
  readonly tune: (machine: string, tuning: Tuning) => Promise<Answer<ResultReply>>;
  readonly remove: (machine: string) => Promise<Answer<ResultReply>>;
  readonly models: (machine: string) => Promise<Answer<Catalog>>;
  readonly workshop: () => Promise<Answer<Workshop>>;
  readonly sessions: (sessions: Sessions) => Promise<Answer<ResultReply>>;
  readonly projectModels: (machine: string) => Promise<Answer<Catalog>>;
  readonly review: (policy: ReviewPolicy) => Promise<Answer<ResultReply>>;
  readonly choose: (chosen: Chosen) => Promise<Answer<ResultReply>>;
  readonly save: (pipeline: SavePipeline) => Promise<Answer<Proposal>>;
  readonly drop: (pipeline: string) => Promise<Answer<Proposal>>;
  readonly accept: (proposal: number) => Promise<Answer<ResultReply>>;
  readonly withdraw: (proposal: number) => Promise<Answer<ResultReply>>;
  readonly skills: () => Promise<Answer<string[]>>;
  readonly skill: (name: string) => Promise<Answer<SkillText>>;
  readonly leave: () => Promise<void>;
}

const Complaint = z.object({ code: z.string().optional(), message: z.string() });
const NOT_YOURS = "admin_only";
const AGAIN = "登录过期了，刷新页面重新登录";

export const why = (
  answer: { readonly kind: "outside" } | { readonly kind: "failed"; readonly reason: string },
): string => (answer.kind === "failed" ? answer.reason : AGAIN);
const LETTERS = "abcdefghijklmnopqrstuvwxyz0123456789";
const LENGTH = 12;

export function freshKey(prefix: "order" | "cmd"): string {
  const bytes = crypto.getRandomValues(new Uint8Array(LENGTH));
  return `${prefix}-${[...bytes].map((byte) => LETTERS[byte % LETTERS.length] ?? "a").join("")}`;
}

export function createApi(send: typeof fetch, project?: string): Api {
  const here = project === undefined ? "/v1" : `/v1/projects/${project}`;
  const ask = async <T extends z.ZodType>(
    shape: T,
    path: string,
    body?: unknown,
    method = "POST",
    signal?: AbortSignal,
  ): Promise<Answer<z.infer<T>>> => {
    const headers = { "Content-Type": "application/json" };
    const init = body === undefined ? {} : { method, headers, body: JSON.stringify(body) };
    let reply: Response;
    try {
      reply = await send(path, signal ? { ...init, signal, cache: "no-store" } : init);
    } catch {
      return { kind: "failed", reason: "连不上工厂，看看网络" };
    }
    const content: unknown = await reply.json().catch(() => undefined);
    const complaint = Complaint.safeParse(content);
    const outside = reply.status === 401 || (reply.status === 403 && complaint.data?.code !== NOT_YOURS);
    if (outside) return { kind: "outside" };
    if (!reply.ok) {
      return {
        kind: "failed",
        reason: complaint.success ? complaint.data.message : `工厂回了 ${reply.status}`,
      };
    }
    const read = shape.safeParse(content);
    return read.success
      ? { kind: "ok", value: read.data }
      : { kind: "failed", reason: "工厂更新过了，刷新一下页面" };
  };
  const machine = (name: string): string => `/v1/machines/${encodeURIComponent(name)}`;
  const knock = (number: string): string => `/v1/knocks/${encodeURIComponent(number)}`;
  const proposal = (number: number): string => `${here}/workshop/proposals/${number}`;
  return {
    install: () => ask(InstallView, "/v1/install"),
    enter: (code) => ask(ResultReply, "/v1/install/code", { code }),
    reuse: () => ask(ResultReply, "/v1/install/reuse", {}),
    adopt: (app) => ask(ResultReply, "/v1/install/existing", app),
    crown: () => ask(ResultReply, "/v1/install/owner", {}),
    draft: (app) => ask(AppDraft, "/v1/install/app", app),
    house: () => ask(HouseView, "/v1/house"),
    files: (choice) => ask(ResultReply, "/v1/house/files", choice, "PUT"),
    trust: (hosts) => ask(ResultReply, "/v1/house/lfs", { hosts }, "PUT"),
    bind: (code) => ask(Binding, "/v1/house/digits", code === undefined ? {} : { code }),
    confirm: (code) => ask(ResultReply, "/v1/house/digits", { code }, "PUT"),
    reset: (word, code) => ask(InstallCode, "/v1/house/reset", { word, code }),
    projects: () => ask(z.array(ProjectView), "/v1/projects"),
    choices: () => ask(Choices, "/v1/choices"),
    preview: (repo) => ask(Preview, `/v1/choices/${repo}`),
    add: (repo, machines) => ask(ResultReply, "/v1/projects", { repo, machines }),
    shut: (repo) => ask(ResultReply, `/v1/projects/${repo}`, {}, "DELETE"),
    give: (repo, machines) => ask(ResultReply, `/v1/projects/${repo}/machines`, { machines }, "PUT"),
    topology: (signal) => ask(z.array(MachineView), "/v1/topology", undefined, "GET", signal),
    everyMachine: () => ask(z.array(MachineView), "/v1/machines"),
    check: (name) => ask(ResultReply, `${here}/machines/${encodeURIComponent(name)}/check`, {}),
    machines: () => ask(z.array(MachineView), `${here}/machines`),
    knocks: () => ask(z.array(KnockView), "/v1/knocks"),
    listenAgain: () => ask(z.array(KnockView), "/v1/knocks", {}),
    admit: (number, name) => ask(ResultReply, knock(number), { machine: name } satisfies JoinMachine),
    turnAway: (number) => ask(ResultReply, knock(number), {}, "DELETE"),
    tune: (name, tuning) => ask(ResultReply, `${here}/machines/${encodeURIComponent(name)}`, tuning, "PUT"),
    remove: (name) => ask(ResultReply, machine(name), {}, "DELETE"),
    models: (name) => ask(Catalog, `${machine(name)}/models`),
    workshop: () => ask(Workshop, `${here}/workshop`),
    sessions: (sessions) => ask(ResultReply, `${here}/workshop/sessions`, sessions, "PUT"),
    projectModels: (name) => ask(Catalog, `${here}/workshop/machines/${encodeURIComponent(name)}/models`),
    review: (policy) => ask(ResultReply, `${here}/workshop/review`, policy, "PUT"),
    choose: (chosen) => ask(ResultReply, `${here}/workshop/models`, chosen, "PUT"),
    save: (pipeline) => ask(Proposal, `${here}/workshop/pipelines`, pipeline),
    drop: (id) => ask(Proposal, `${here}/workshop/pipelines/${encodeURIComponent(id)}`, {}, "DELETE"),
    accept: (number) => ask(ResultReply, proposal(number), {}),
    withdraw: (number) => ask(ResultReply, proposal(number), {}, "DELETE"),
    skills: () => ask(z.array(z.string()), `${here}/workshop/skills`),
    skill: (name) => ask(SkillText, `${here}/workshop/skills/${encodeURIComponent(name)}`),
    me: () => ask(Me, `${here}/me`),
    shop: () => ask(Shop, `${here}/shop`),
    orders: () => ask(z.array(OrderView), `${here}/orders`),
    order: (number) => ask(OrderView, `${here}/orders/${number}`),
    events: (number) => ask(z.array(EventView), `${here}/orders/${number}/events`),
    place: (order) => ask(OrderView, `${here}/orders`, order),
    command: (number, key, command) =>
      ask(OrderView, `${here}/orders/${number}/commands`, { key, command } satisfies CommandOrder),
    leave: async () => {
      await send("/logout", { method: "POST" });
    },
  };
}
