import { z } from "zod";
import { CindyError, type Cindy, type Session } from "../cindy/cindy.ts";
import type { RunResult, Work } from "../generated/protocol.ts";
import type { Link } from "../link/link.ts";
import { fit } from "./fit.ts";
import { briefing, lacking, nudge } from "./hand-in.ts";

const Note = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("opened"), session: z.string(), revision: z.number() }),
  z.object({
    kind: z.literal("asked"),
    session: z.string(),
    hostRun: z.string(),
    reminders: z.number().default(0),
    delivers: z.boolean().default(false),
    quietSinceMs: z.number().optional(),
  }),
]);
type Note = z.infer<typeof Note>;
type Asked = Extract<Note, { kind: "asked" }>;
const Notebook = z.object({ runs: z.record(z.string(), Note) });

interface Waiting {
  readonly work: Work;
  readonly sinceMs: number;
}

export interface MachineNeeds {
  readonly cindy: Pick<
    Cindy,
    "createSession" | "getSession" | "send" | "getRun" | "cancel" | "readMessage" | "load" | "save"
  >;
  readonly link: Link;
  readonly nowMs: () => number;
}

export interface Machine {
  readonly step: () => Promise<void>;
  readonly settled: (run: string) => void;
  readonly alive: (run: string) => void;
}

const BUSY_WAIT_MS = 2_000;
const IDLE_WAIT_MS = 20_000;
const GIVE_UP_MS = 10 * 60_000;
const QUIET_MS = 10 * 60_000;
const RUN_LIMIT = 200;
const REMINDER_LIMIT = 2;

export function createMachine({ cindy, link, nowMs }: MachineNeeds): Machine {
  const waiting = new Map<string, Waiting>();
  const settled = new Set<string>();
  const alive = new Set<string>();
  let notes: ReadonlyMap<string, Note> | undefined;

  const remember = async (next: ReadonlyMap<string, Note>): Promise<void> => {
    await cindy.save({ runs: Object.fromEntries(next) });
    notes = next;
  };

  const recall = async (): Promise<ReadonlyMap<string, Note>> => {
    if (notes) return notes;
    const saved = await cindy.load();
    const book = Notebook.safeParse(saved);
    notes = new Map(book.success ? Object.entries(book.data.runs) : []);
    return notes;
  };

  const write = async (run: string, note: Note): Promise<void> => {
    await remember(new Map([...(await recall()), [run, note]]));
  };

  const forget = async (runs: readonly string[]): Promise<void> => {
    for (const run of runs) waiting.delete(run);
    const kept = [...(await recall())].filter(([known]) => !runs.includes(known));
    if (kept.length !== (await recall()).size) await remember(new Map(kept));
  };

  const abandon = async (runs: readonly string[]): Promise<void> => {
    const known = await recall();
    const busy = runs.flatMap((run) => {
      const note = settled.has(run) ? undefined : known.get(run);
      return note?.kind === "asked" ? [{ run, hostRun: note.hostRun }] : [];
    });
    await forget(runs);
    for (const { run, hostRun } of busy) await letGo(run, hostRun);
  };

  const letGo = async (run: string, hostRun: string): Promise<void> => {
    try {
      await cindy.cancel(hostRun, `${run}-cancel`);
    } catch (error) {
      if (!(error instanceof CindyError) || error.code !== "TASK_NOT_FOUND") throw error;
    }
  };

  const deliver = async (run: string, result: RunResult): Promise<string | undefined> => {
    const delivery = await link.submit(run, result);
    if (delivery.kind === "incomplete") return delivery.reason;
    if (delivery.kind !== "later") await forget([run]);
    return undefined;
  };

  const giveBack = async (run: string, session: string | undefined, reason: string): Promise<void> => {
    const short = fit(reason, link.answerLimitBytes());
    await deliver(run, { kind: "failed", reason: short, ...(session === undefined ? {} : { session }) });
  };

  const open = async (run: string, session: Session): Promise<Session> => {
    await write(run, { kind: "opened", session: session.id, revision: session.revision });
    return session;
  };

  const openSession = async ({ run, session }: Work): Promise<Session> =>
    open(
      run,
      typeof session === "string"
        ? await cindy.getSession(session)
        : await cindy.createSession(`${run}-open`, `工厂 ${run}`),
    );

  const send = async (session: Session, run: string, text: string): Promise<string> => {
    try {
      return await cindy.send(session, run, text);
    } catch (error) {
      if (!(error instanceof CindyError) || error.code !== "REVISION_CONFLICT") throw error;
      return cindy.send(await open(run, await cindy.getSession(session.id)), run, text);
    }
  };

  const ask = async ({ work, sinceMs }: Waiting): Promise<void> => {
    const { run, delivers } = work;
    const text = work.text + briefing(work);
    const note = (await recall()).get(run);
    if (note?.kind === "asked") {
      waiting.delete(run);
      return;
    }
    if (!note && (await recall()).size >= RUN_LIMIT) {
      await giveBack(run, undefined, "手上的活太多，接不下了");
      return;
    }
    try {
      const session = note ? { id: note.session, revision: note.revision } : await openSession(work);
      if (!(await link.attach(run, session.id))) return;
      const hostRun = await send(session, run, text);
      await write(run, { kind: "asked", session: session.id, hostRun, reminders: 0, delivers });
      waiting.delete(run);
    } catch (error) {
      if (!(error instanceof CindyError)) throw error;
      if (error.retryable && nowMs() - sinceMs < GIVE_UP_MS) return;
      await giveBack(run, note?.session, error.message);
    }
  };

  const remind = async (run: string, note: Asked, text: string, reason: string): Promise<void> => {
    if (note.reminders >= REMINDER_LIMIT) {
      await giveBack(run, note.session, `催了 ${note.reminders} 次，${reason}`);
      return;
    }
    const reminders = note.reminders + 1;
    const session = await cindy.getSession(note.session);
    const round = note.quietSinceMs === undefined ? "" : `${note.quietSinceMs}-`;
    const key = `${run}-remind-${round}${reminders}`;
    const hostRun = await cindy.send(session, key, text);
    await write(run, { ...note, session: session.id, hostRun, reminders, quietSinceMs: undefined });
  };

  const watch = async (run: string, note: Asked): Promise<void> => {
    if (note.quietSinceMs === undefined) await write(run, { ...note, quietSinceMs: nowMs() });
    else if (nowMs() - note.quietSinceMs >= QUIET_MS) await remind(run, note, nudge(run), "还是没有交结论");
  };

  const collect = async (run: string, note: Asked): Promise<void> => {
    const { session, hostRun } = note;
    try {
      const state = await cindy.getRun(hostRun);
      switch (state.kind) {
        case "working":
          return;
        case "failed":
          await giveBack(run, session, state.reason);
          return;
        case "answered": {
          if (note.delivers) {
            await watch(run, note);
            return;
          }
          const answer = fit(await cindy.readMessage(session, state.message), link.answerLimitBytes());
          const lack = await deliver(run, { kind: "answered", session, answer });
          if (lack !== undefined) await remind(run, note, lacking(run, lack), lack);
          return;
        }
      }
    } catch (error) {
      if (!(error instanceof CindyError)) throw error;
      if (!error.retryable) await giveBack(run, session, error.message);
    }
  };

  const catchUp = async (): Promise<void> => {
    const [done, busy] = [[...settled], [...alive]];
    await forget(done);
    for (const run of done) settled.delete(run);
    for (const run of busy) {
      const note = (await recall()).get(run);
      if (note?.kind === "asked") await write(run, { ...note, reminders: 0, quietSinceMs: undefined });
      alive.delete(run);
    }
  };

  return {
    settled: (run) => {
      settled.add(run);
    },
    alive: (run) => {
      alive.add(run);
    },
    step: async () => {
      await catchUp();
      const busy = waiting.size > 0 || (await recall()).size > 0;
      const { works, dropped, open } = await link.next(busy ? BUSY_WAIT_MS : IDLE_WAIT_MS);
      const known = [...waiting.keys(), ...(await recall()).keys()];
      const gone = open === undefined ? [] : known.filter((run) => !open.includes(run));
      for (const work of works) {
        waiting.set(work.run, { work, sinceMs: waiting.get(work.run)?.sinceMs ?? nowMs() });
      }
      await abandon([...dropped, ...gone]);
      if (link.state().kind !== "online") return;
      for (const one of [...waiting.values()]) await ask(one);
      await catchUp();
      for (const [run, note] of await recall()) {
        if (note.kind === "asked") await collect(run, note);
      }
    },
  };
}
