import { CindyError, type Cindy, type HostRun } from "../src/cindy/cindy.ts";

interface Sent {
  readonly session: string;
  readonly revision: number;
  readonly text: string;
  state: HostRun;
}

type Sessions = Pick<
  Cindy,
  "createSession" | "getSession" | "send" | "getRun" | "cancel" | "readMessage" | "load" | "save"
>;

export class FakeCindy implements Sessions {
  readonly sessions = new Map<string, { id: string; revision: number }>();
  readonly sent = new Map<string, Sent>();
  readonly messages = new Map<string, string>();
  readonly troubles: CindyError[] = [];
  saved: unknown = {};
  dieAfterSend = false;
  private readonly created = new Map<string, string>();

  readonly createSession = (requestKey: string): Promise<{ id: string; revision: number }> =>
    this.answer(() => {
      const id = this.created.get(requestKey) ?? `s-${this.sessions.size + 1}`;
      this.created.set(requestKey, id);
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

  readonly getRun = (hostRun: string): Promise<HostRun> =>
    this.answer(() => {
      const run = this.sent.get(hostRun);
      if (!run) throw new CindyError("TASK_NOT_FOUND", "没有这次执行", false);
      return run.state;
    });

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
