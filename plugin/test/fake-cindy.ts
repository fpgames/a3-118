import {
  CindyError,
  type Cindy,
  type Entry,
  type HostRun,
  type Listing,
  type Place,
  type Preferences,
  type Runtime,
  type Worker,
} from "../src/cindy/cindy.ts";
import type { Model, Prompt } from "../src/generated/protocol.ts";

export const entry = (more: Partial<Entry> = {}): Entry => ({
  id: "coast-3",
  name: "Coast 3",
  engine: "codex",
  engineName: undefined,
  provider: "coast",
  providerName: "Coast",
  about: "",
  efforts: ["low", "high"],
  effortNames: {},
  usualEffort: "low",
  speeds: [],
  shown: true,
  ...more,
});

export const model = (more: Partial<Model> = {}): Model => ({
  engine: "codex",
  provider: "coast",
  model: "coast-3",
  effort: "low",
  fast: "off",
  name: "Coast 3",
  source: "Coast",
  ...more,
});

export const open = (
  entries: readonly Entry[],
  more: Partial<Extract<Listing, { kind: "open" }>> = {},
): Listing => ({
  kind: "open",
  entries,
  locations: [],
  groups: [],
  ...more,
});

interface Sent {
  readonly session: string;
  readonly revision: number;
  readonly text: string;
  state: HostRun;
}

type Sessions = Pick<
  Cindy,
  | "models"
  | "preferences"
  | "hasProject"
  | "cloneProject"
  | "hideProject"
  | "createSession"
  | "getSession"
  | "setModel"
  | "runtimeOf"
  | "workers"
  | "prompt"
  | "isBusy"
  | "send"
  | "steer"
  | "getRun"
  | "cancel"
  | "archive"
  | "readMessage"
  | "load"
  | "save"
>;

export class FakeCindy implements Sessions {
  readonly sessions = new Map<string, { id: string; revision: number }>();
  readonly sent = new Map<string, Sent>();
  readonly messages = new Map<string, string>();
  readonly troubles: CindyError[] = [];
  saved: unknown = {};
  dieAfterSend = false;
  private readonly created = new Map<string, string>();

  readonly shelves = new Map<string | undefined, Listing>([[undefined, open([])]]);
  readonly runtimes = new Map<string, Runtime>();
  team: Worker[] = [];
  held: Prompt | undefined;
  blind = false;
  busy = false;
  liked: Preferences = { favorites: [], recents: [] };

  readonly models = (device?: string): Promise<Listing> =>
    Promise.resolve(this.shelves.get(device) ?? { kind: "closed", reason: "不在线" });

  readonly preferences = (): Promise<Preferences> => Promise.resolve(this.liked);

  readonly runtimeOf = (session: string): Promise<Runtime> =>
    this.answer(() => this.runtimes.get(session) ?? { engine: "pi", provider: "team", model: "usual" });

  readonly workers = (): Promise<readonly Worker[]> => this.answer(() => this.team);

  readonly isBusy = (): Promise<boolean> => Promise.resolve(this.busy);

  readonly prompt = (): Promise<Prompt | undefined> =>
    this.blind ? Promise.reject(new CindyError("REFUSED", "看不了", false)) : Promise.resolve(this.held);

  readonly setModel = (session: { id: string }, chosen: Model): Promise<{ id: string; revision: number }> =>
    this.answer(() => {
      const known = this.find(session.id);
      known.revision += 1;
      this.use(known.id, chosen);
      return { ...known };
    });

  readonly projects = new Map<string, string>();
  readonly titles = new Map<string, string>();
  readonly places = new Map<string, Place>();
  readonly cloned: string[] = [];
  readonly cloneTroubles: CindyError[] = [];

  readonly hasProject = (project: string): Promise<boolean> => Promise.resolve(this.projects.has(project));

  readonly cloneProject = (url: string, name: string): Promise<string> => {
    const trouble = this.cloneTroubles.shift();
    if (trouble) return Promise.reject(trouble);
    this.cloned.push(url);
    const project = `/projects/${name}-${this.cloned.length}`;
    this.projects.set(project, url);
    return Promise.resolve(project);
  };

  readonly saveFile = (): Promise<never> => Promise.reject(new Error("存文件由插件的工具去做"));

  readonly uploadFile = (): Promise<never> => Promise.reject(new Error("传代码由插件的工具去做"));

  readonly hideProject = (project: string): Promise<void> => {
    this.projects.delete(project);
    return Promise.resolve();
  };

  readonly createSession = (
    requestKey: string,
    title?: string,
    chosen?: Model,
    place?: Place,
  ): Promise<{ id: string; revision: number }> =>
    this.answer(() => {
      const id = this.created.get(requestKey) ?? `s-${this.sessions.size + 1}`;
      this.created.set(requestKey, id);
      if (chosen) this.use(id, chosen);
      if (place) this.places.set(id, place);
      if (title) this.titles.set(id, title);
      const session = this.sessions.get(id) ?? { id, revision: 1 };
      this.sessions.set(id, session);
      return { ...session };
    });

  readonly getSession = (id: string): Promise<{ id: string; revision: number }> =>
    this.answer(() => ({ ...this.find(id) }));

  readonly send = (
    session: { id: string; revision: number },
    requestKey: string,
    text: string,
  ): Promise<string> =>
    this.answer(() => {
      const hostRun = `host-${requestKey}`;
      const known = this.sent.get(hostRun);
      if (known) {
        if (known.text !== text || known.revision !== session.revision)
          throw new CindyError("IDEMPOTENCY_CONFLICT", "同一个编号换了内容", false);
        return hostRun;
      }
      if (this.find(session.id).revision !== session.revision) {
        throw new CindyError("REVISION_CONFLICT", "会话的设置变了", false);
      }
      this.sent.set(hostRun, {
        session: session.id,
        revision: session.revision,
        text,
        state: { kind: "working" },
      });
      if (this.dieAfterSend) {
        this.dieAfterSend = false;
        throw new Error("就在这时被关掉了");
      }
      return hostRun;
    });

  readonly steered = new Map<string, { session: string; text: string }>();
  readonly steer = (session: string, requestKey: string, text: string): Promise<void> =>
    this.answer(() => {
      this.steered.set(requestKey, { session: this.find(session).id, text });
    });

  readonly getRun = (hostRun: string): Promise<HostRun> =>
    this.answer(() => {
      const run = this.sent.get(hostRun);
      if (!run) throw new CindyError("TASK_NOT_FOUND", "没有这次执行", false);
      return run.state;
    });

  readonly archived: string[] = [];
  readonly archiveTroubles: CindyError[] = [];
  readonly archive = (session: string): Promise<void> => {
    const trouble = this.archiveTroubles.shift();
    if (trouble) return Promise.reject(trouble);
    this.archived.push(session);
    return Promise.resolve();
  };

  readonly cancel = (hostRun: string, requestKey: string): Promise<void> =>
    this.answer(() => {
      const run = this.sent.get(hostRun);
      if (!run) throw new CindyError("TASK_NOT_FOUND", "没有这次执行", false);
      if (requestKey === "") throw new CindyError("INVALID_REQUEST", "没有带操作编号", false);
      if (run.state.kind === "working") run.state = { kind: "failed", reason: "停手了" };
    });

  readonly readMessage = (_session: string, message: string): Promise<string> =>
    this.answer(() => {
      const text = this.messages.get(message);
      if (text === undefined) throw new CindyError("MESSAGE_NOT_FOUND", "没有这条消息", false);
      return text;
    });

  readonly load = (): Promise<unknown> => Promise.resolve(structuredClone(this.saved));

  readonly save = (value: Readonly<Record<string, unknown>>): Promise<void> => {
    this.saved = structuredClone(value);
    return Promise.resolve();
  };

  finish(run: string, state: string | HostRun): void {
    const sent = this.sent.get(`host-${run}`);
    if (!sent) throw new Error(`还没有对会话说过 ${run}`);
    if (typeof state === "string") {
      this.messages.set(`m-${run}`, state);
      sent.state = { kind: "answered", message: `m-${run}` };
    } else {
      sent.state = state;
    }
  }

  private use(session: string, { engine, provider, model, device }: Model): void {
    const place = typeof device === "string" ? { device } : {};
    this.runtimes.set(session, { engine, provider, model, ...place });
  }

  private find(id: string): { id: string; revision: number } {
    const session = this.sessions.get(id);
    if (!session) throw new CindyError("TASK_NOT_FOUND", "没有这个会话", false);
    return session;
  }

  private answer<T>(work: () => T): Promise<T> {
    return new Promise((done, fail) => {
      const trouble = this.troubles.shift();
      if (trouble) {
        fail(trouble);
        return;
      }
      try {
        done(work());
      } catch (error) {
        fail(error instanceof Error ? error : new Error(String(error)));
      }
    });
  }
}
