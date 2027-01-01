import { z } from "zod";
import { CindyError, type Cindy, type Session } from "../cindy/cindy.ts";
import { Model, type Prompt, type Reply, type RunResult, type Work } from "../generated/protocol.ts";
import type { Link } from "../link/link.ts";
import { fit } from "./fit.ts";
import { briefing, handing, lacking, nudge, overheard, resume, told } from "./hand-in.ts";
import * as models from "./models.ts";
import { Home, createProjects, type Homes } from "./project.ts";

const Note = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("opened"), session: z.string(), revision: z.number() }),
  z.object({
    kind: z.literal("asked"),
    session: z.string(),
    hostRun: z.string(),
    reminders: z.number().default(0),
    delivers: z.boolean().default(false),
    review: z.boolean().optional(),
    team: z.boolean().default(false),
    model: Model.optional(),
    quietSinceMs: z.number().optional(),
    calls: z.number().default(0),
    asking: z.boolean().default(false),
    answered: z.number().default(0),
    nudged: z.number().default(0),
  }),
]);
type Note = z.infer<typeof Note>;
type Asked = Extract<Note, { kind: "asked" }>;
const Notebook = z.object({
  runs: z.record(z.string(), Note),
  home: Home.optional().catch(undefined),
  homes: z.record(z.string(), Home).optional().catch(undefined),
});

interface Waiting {
  readonly work: Work;
  readonly sinceMs: number;
}

interface Tidying {
  readonly session: string;
  readonly afterMs: number;
}

interface Seen {
  readonly prompt: Prompt | undefined;
  readonly atMs: number;
  readonly heldAtMs: number | undefined;
}

export interface MachineNeeds {
  readonly cindy: Pick<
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
  readonly link: Link;
  readonly nowMs: () => number;
}

export type Waited = "nobody" | "still" | "gone";

export type Inspected =
  { readonly ok: true; readonly used?: string } | { readonly ok: false; readonly reason: string };

export type Sheet =
  { readonly ok: true; readonly text: string } | { readonly ok: false; readonly reason: string };

export interface Machine {
  readonly permits: (session: string, tool: string, args: unknown) => Promise<boolean>;
  readonly sheet: (run: string, session: string) => Promise<Sheet>;
  readonly inspect: (run: string, session: string) => Promise<Inspected>;
  readonly wait: (run: string) => Promise<Waited>;
  readonly asking: (run: string, session: string | undefined) => Promise<boolean>;
  readonly step: () => Promise<void>;
  readonly settled: (run: string) => void;
  readonly alive: (run: string) => void;
}

const BUSY_WAIT_MS = 2_000;
const IDLE_WAIT_MS = 20_000;
const GIVE_UP_MS = 10 * 60_000;
const QUIET_MS = 10 * 60_000;
const BROKEN_MS = 60_000;
const LOOK_EVERY_MS = 10_000;
const JUST_MS = 30_000;
const BUSY_MS = 5 * 60_000;
const CALL_LIMIT = 20;
const UNANSWERED =
  "会话停下来等人点确认，叫了很多次都没有人点，先停下。去 Cindy 里看它要做什么，再点重试，会重新问一次";
const NO_ROUTE = "ROUTE_UNAVAILABLE";
const NOTEBOOK_LIMIT_BYTES = 15_000_000;
const PAGE_BYTES = 1_000;
const REMINDER_LIMIT = 2;
const TIDY_AGAIN_MS = 60_000;
const GONE = "TASK_NOT_FOUND";

const NO_SHEET = "没有这张任务单，可能已经做完，或者撤销了。不用再做，回报一声就行";
const NOT_FOR_MAIN = "这张任务单是给协同会话做的，主会话不做。开好协同会话，让它自己来取";

const sheetOf = (work: Work): string | undefined =>
  work.team && typeof work.sheet === "string" ? work.sheet : undefined;
const leadOf = (text: string, sheet: string): string =>
  text.endsWith(sheet) ? text.slice(0, -sheet.length).trimEnd() : text;

const titled = (run: string, branch: string | undefined, repo: string | undefined): string => {
  if (branch === undefined) return `工厂 ${run}`;
  if (branch === "HEAD") return `工厂准备 ${repo?.split("/").at(-1) ?? ""}`;
  return `工厂 #${branch.split("/").at(-1) ?? ""}`;
};

export function createMachine({ cindy, link, nowMs }: MachineNeeds): Machine {
  const waiting = new Map<string, Waiting>();
  const settled = new Set<string>();
  const alive = new Set<string>();
  const asking = new Set<string>();
  const replies = new Map<string, Reply>();
  const remarks = new Map<string, Reply>();
  const tidies = new Map<string, Tidying>();
  const seen = new Map<string, Seen>();
  const refused = new Set<string>();
  const sheets = new Map<string, string>();
  const projects = createProjects({ cindy, nowMs });
  let notes: ReadonlyMap<string, Note> | undefined;
  let homes: Homes = {};

  const remember = async (next: ReadonlyMap<string, Note>, places = homes): Promise<void> => {
    const known = Object.keys(places).length > 0 ? { homes: places } : {};
    await cindy.save({ runs: Object.fromEntries(next), ...known });
    notes = next;
    homes = places;
  };

  const recall = async (): Promise<ReadonlyMap<string, Note>> => {
    if (notes) return notes;
    const saved = await cindy.load();
    const book = Notebook.safeParse(saved);
    notes = new Map(book.success ? Object.entries(book.data.runs) : []);
    const old = book.data?.home;
    homes = book.data?.homes ?? (old ? { [old.url]: old } : {});
    return notes;
  };

  const isFull = async (): Promise<boolean> => {
    const book = JSON.stringify({ runs: Object.fromEntries(await recall()), homes });
    return new TextEncoder().encode(book).length + PAGE_BYTES > NOTEBOOK_LIMIT_BYTES;
  };

  const write = async (run: string, note: Note): Promise<void> => {
    await remember(new Map([...(await recall()), [run, note]]));
  };

  const forget = async (runs: readonly string[]): Promise<void> => {
    for (const run of runs) {
      waiting.delete(run);
      seen.delete(run);
      refused.delete(run);
      sheets.delete(run);
      asking.delete(run);
      replies.delete(run);
    }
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
      if (!(error instanceof CindyError) || error.code !== GONE) throw error;
    }
  };

  const tidy = async (run: string, { session, afterMs }: Tidying): Promise<void> => {
    if (nowMs() < afterMs) return;
    tidies.set(run, { session, afterMs: nowMs() + TIDY_AGAIN_MS });
    try {
      await cindy.archive(session);
    } catch (error) {
      if (!(error instanceof CindyError)) throw error;
      if (error.code !== GONE) {
        console.error("工作目录还没清掉，过会儿再清", error);
        return;
      }
    }
    if (await link.tidied(run)) tidies.delete(run);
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

  const prepare = async (): Promise<void> => {
    await recall();
    const { save, tell } = await projects.step(homes);
    if (save) await remember(await recall(), save);
    for (const { id, state } of tell) await link.prepared(id, state);
  };

  const fresh = async (
    { run, branch, repo, review, look, permission }: Work,
    model: Model | undefined,
  ): Promise<Session> => {
    const directory = projects.directory(repo ?? undefined);
    if (branch && !directory) throw new CindyError("NOT_READY", "这台电脑上的项目还没准备好", true);
    const place =
      directory && branch
        ? {
            project: directory,
            branch,
            ...(permission ? { permission } : {}),
            ...(review === true ? { review: true } : {}),
          }
        : undefined;
    if (permission && (!place || !repo))
      throw new CindyError("NOT_READY", "会话权限只能用在对应的项目里", false);
    if (review === true && (!place || branch !== "HEAD"))
      throw new CindyError("NOT_READY", "评审只能在主线新开会话", false);
    const title =
      typeof look === "number"
        ? `工头看 #${look}`
        : review === true
          ? "工厂独立评审 " + (repo?.split("/").at(-1) ?? "")
          : titled(run, branch ?? undefined, repo ?? undefined);
    return open(run, await cindy.createSession(`${run}-open`, title, model, place));
  };

  const openSession = async ({ work, sinceMs }: Waiting): Promise<Session> => {
    const { run, session, team, model } = work;
    const own = team ? undefined : (model ?? undefined);
    if (work.review === true || typeof session !== "string") return fresh(work, own);
    if (await cindy.isBusy(session)) {
      if (nowMs() - sinceMs < BUSY_MS) throw new CindyError("STILL_BUSY", "会话还没停下来", true);
      return fresh(work, own);
    }
    const known = await cindy.getSession(session);
    return open(run, own === undefined ? known : await cindy.setModel(known, own));
  };

  const unfit = async (run: string, reason: string): Promise<void> => {
    await deliver(run, { kind: "unfit", reason: fit(reason, link.answerLimitBytes()) });
  };

  const send = async (session: Session, run: string, text: string): Promise<string> => {
    try {
      return await cindy.send(session, run, text);
    } catch (error) {
      if (!(error instanceof CindyError) || error.code !== "REVISION_CONFLICT") throw error;
      return cindy.send(await open(run, await cindy.getSession(session.id)), run, text);
    }
  };

  const ask = async (one: Waiting): Promise<void> => {
    const { work, sinceMs } = one;
    const { run, delivers, team } = work;
    const model = work.model ?? undefined;
    const sheet = sheetOf(work);
    if (sheet !== undefined) sheets.set(run, sheet + briefing(work));
    const text =
      typeof work.look === "number"
        ? work.text
        : work.review === true
          ? work.text +
            "\n本次执行编号 " +
            run +
            "，只用 get_files 取先前的产物。直接回复完整报告，不调用 deliver、交代码、改文件、评论、批准或合并。"
          : sheet === undefined
            ? work.text + briefing(work)
            : leadOf(work.text, sheet) + handing(run);
    const note = (await recall()).get(run);
    if (note?.kind === "asked") {
      waiting.delete(run);
      return;
    }
    if (!note && (await isFull())) {
      waiting.set(run, { work, sinceMs: nowMs() });
      return;
    }
    try {
      const lack =
        note || model === undefined
          ? undefined
          : await models.lacking(
              cindy,
              model,
              work.review === true || !work.session ? work.permission : undefined,
            );
      if (lack !== undefined) {
        await unfit(run, lack);
        return;
      }
      const session = note ? { id: note.session, revision: note.revision } : await openSession(one);
      if (!(await link.attach(run, session.id))) return;
      const hostRun = await send(session, run, text);
      const about = {
        delivers,
        team,
        ...(work.review === true ? { review: true } : {}),
        ...(model === undefined ? {} : { model }),
      };
      const start = { reminders: 0, calls: 0, asking: false, answered: 0, nudged: 0 };
      await write(run, { kind: "asked", session: session.id, hostRun, ...start, ...about });
      waiting.delete(run);
    } catch (error) {
      if (!(error instanceof CindyError)) throw error;
      if (error.retryable && nowMs() - sinceMs < GIVE_UP_MS) return;
      if (error.code === NO_ROUTE && model !== undefined) await unfit(run, error.message);
      else await giveBack(run, note?.session, error.message);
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

  const callBack = async (run: string, note: Asked): Promise<void> => {
    if (note.calls >= CALL_LIMIT) {
      await giveBack(run, note.session, UNANSWERED);
      return;
    }
    const calls = note.calls + 1;
    const session = await cindy.getSession(note.session);
    const hostRun = await cindy.send(session, `${run}-call-${calls}`, resume(run));
    seen.delete(run);
    await write(run, { ...note, session: session.id, hostRun, calls, quietSinceMs: undefined });
  };

  const pass = async (run: string, reply: Reply): Promise<void> => {
    const note = (await recall()).get(run);
    if (note?.kind !== "asked") return;
    try {
      if (reply.number > note.answered) {
        if ((await cindy.getRun(note.hostRun)).kind !== "answered") return;
        const session = await cindy.getSession(note.session);
        const hostRun = await cindy.send(session, `${run}-answer-${reply.number}`, told(reply, note.team));
        const fresh = { reminders: 0, quietSinceMs: undefined, asking: false, answered: reply.number };
        await write(run, { ...note, session: session.id, hostRun, ...fresh });
      }
      if (await link.heard(run, reply.number)) replies.delete(run);
    } catch (error) {
      if (!(error instanceof CindyError)) throw error;
      if (!error.retryable) await giveBack(run, note.session, error.message);
    }
  };

  const passOn = async (key: string, remark: Reply): Promise<void> => {
    const { run, number } = remark;
    const note = (await recall()).get(run);
    if (note?.kind === "opened" || waiting.has(run)) return;
    if (note === undefined) {
      remarks.delete(key);
      return;
    }
    try {
      if (!note.team && number > note.nudged) {
        const [requestKey, text] = [`${run}-remark-${number}`, overheard(remark)];
        const going = await cindy.getRun(note.hostRun);
        if (going.kind === "working" && going.queued === true) return;
        if (going.kind === "answered" && !(await cindy.isBusy(note.session))) {
          const session = await cindy.getSession(note.session);
          const hostRun = await cindy.send(session, requestKey, text);
          const fresh = { reminders: 0, quietSinceMs: undefined, nudged: number };
          await write(run, { ...note, session: session.id, hostRun, ...fresh });
        } else {
          await cindy.steer(note.session, requestKey, text);
          await write(run, { ...note, nudged: number });
        }
      }
    } catch (error) {
      if (!(error instanceof CindyError)) throw error;
      if (error.retryable) return;
    }
    if (await link.nudged(run, number)) remarks.delete(key);
  };

  const watch = async (run: string, note: Asked): Promise<void> => {
    if (note.asking) {
      await isPrompted(run, note.session);
      return;
    }
    const quietMs = nowMs() - (note.quietSinceMs ?? nowMs());
    if (await isPrompted(run, note.session)) {
      if (note.quietSinceMs !== undefined) await write(run, { ...note, quietSinceMs: undefined });
    } else if (nowMs() - (seen.get(run)?.heldAtMs ?? -JUST_MS) < JUST_MS) await callBack(run, note);
    else if (note.quietSinceMs === undefined) await write(run, { ...note, quietSinceMs: nowMs() });
    else if (note.team && quietMs >= BROKEN_MS && (await isBroken(note.session)))
      await giveBack(run, note.session, "协同会话出错停下了，原因在那台电脑的会话里");
    else if (nowMs() - note.quietSinceMs >= QUIET_MS) await remind(run, note, nudge(run), "还是没有交结论");
  };

  const isBroken = async (session: string): Promise<boolean> => {
    const workers = await cindy.workers(session);
    return workers.length > 0 && workers.every(({ broken }) => broken);
  };

  const isPrompted = async (run: string, session: string): Promise<boolean> => {
    const known = seen.get(run);
    if (known && nowMs() - known.atMs < LOOK_EVERY_MS) return known.prompt !== undefined;
    const prompt = await cindy.prompt(session).catch((error: unknown) => {
      if (!(error instanceof CindyError)) throw error;
      console.error("看不出会话在不在等人", error);
      return known?.prompt;
    });
    const same = known?.prompt?.session === prompt?.session && known?.prompt?.what === prompt?.what;
    if ((known && same) || (await link.prompted(run, prompt))) {
      const heldAtMs = prompt ? nowMs() : known?.heldAtMs;
      seen.set(run, { prompt, atMs: nowMs(), heldAtMs });
    }
    return prompt !== undefined;
  };

  const wait = async (run: string): Promise<Waited> => {
    const note = (await recall()).get(run);
    if (note?.kind !== "asked") return "nobody";
    const prompt = await cindy.prompt(note.session).catch((error: unknown) => {
      if (!(error instanceof CindyError)) throw error;
      return undefined;
    });
    if (prompt) {
      refused.add(run);
      return "still";
    }
    return refused.delete(run) ? "gone" : "nobody";
  };

  const inspect = async (run: string, session: string): Promise<Inspected> => {
    const note = (await recall()).get(run);
    if (note?.kind !== "asked") return { ok: true };
    const { team, model } = note;
    try {
      const workers = team ? await cindy.workers(note.session) : [];
      const worker = workers.find((one) => one.session === session)?.runtime;
      const used = session === note.session ? await cindy.runtimeOf(session) : worker;
      if (!used) {
        if (model === undefined) return { ok: true };
        return { ok: false, reason: "还查不到你用的是哪个模型，过一会儿再交一次" };
      }
      const wanted = team && session === note.session ? undefined : model;
      const name = await models.nameOf(cindy, used, wanted);
      if (wanted === undefined || models.matches(used, wanted)) return { ok: true, used: name };
      const again = "告诉主会话，照任务单里的参数重新开一个协同会话来做";
      return { ok: false, reason: `这个节点指定用「${wanted.name}」，你用的是「${name}」，不能交。${again}` };
    } catch (error) {
      if (!(error instanceof CindyError)) throw error;
      return model === undefined
        ? { ok: true }
        : { ok: false, reason: `现在查不到你用的是哪个模型，过一会儿再交一次。${error.message}` };
    }
  };

  const show = async (look: string): Promise<void> => {
    try {
      await link.show(look, await models.collect(cindy));
    } catch (error) {
      console.error("模型清单没交上去", error);
    }
  };

  const collect = async (run: string, note: Asked): Promise<void> => {
    const { session, hostRun } = note;
    try {
      const state = await cindy.getRun(hostRun);
      switch (state.kind) {
        case "working":
          await isPrompted(run, session);
          return;
        case "failed":
          await giveBack(run, session, note.model ? `${note.model.name}：${state.reason}` : state.reason);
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
    for (const run of [...asking]) {
      const note = (await recall()).get(run);
      if (note?.kind === "asked") await write(run, { ...note, asking: true, quietSinceMs: undefined });
      asking.delete(run);
    }
  };

  const sheet = async (run: string, session: string): Promise<Sheet> => {
    const text = sheets.get(run);
    if (text === undefined) return { ok: false, reason: NO_SHEET };
    const isMain = (await recall()).get(run)?.session === session;
    return isMain ? { ok: false, reason: NOT_FOR_MAIN } : { ok: true, text };
  };

  return {
    permits: async (session, tool, args) => {
      for (const [run, note] of await recall()) {
        if (note.session !== session) continue;
        if ((note.kind === "asked" && note.review === true) || waiting.get(run)?.work.review === true) {
          return tool === "get_files" && z.object({ run: z.literal(run) }).safeParse(args).success;
        }
      }
      return true;
    },
    sheet,
    inspect,
    wait,
    asking: async (run, session) => {
      asking.add(run);
      const note = (await recall()).get(run);
      return session === undefined || note === undefined || note.session === session;
    },
    settled: (run) => {
      settled.add(run);
    },
    alive: (run) => {
      alive.add(run);
    },
    step: async () => {
      await catchUp();
      const busy = waiting.size > 0 || (await recall()).size > 0;
      const heard = await link.next(busy || projects.busy() ? BUSY_WAIT_MS : IDLE_WAIT_MS);
      const { works, dropped, looks, open, repos } = heard;
      for (const reply of heard.replies) replies.set(reply.run, reply);
      for (const remark of heard.remarks) remarks.set(`${remark.run} ${remark.number}`, remark);
      for (const { run, session } of heard.tidies) tidies.set(run, { session, afterMs: 0 });
      if (repos) projects.want(repos);
      for (const look of looks) void show(look);
      const known = [...waiting.keys(), ...(await recall()).keys()];
      const gone = open === undefined ? [] : known.filter((run) => !open.includes(run));
      for (const work of works) {
        waiting.set(work.run, { work, sinceMs: waiting.get(work.run)?.sinceMs ?? nowMs() });
      }
      await abandon([...dropped, ...gone]);
      if (link.state().kind !== "online") return;
      await prepare();
      for (const one of [...waiting.values()]) await ask(one);
      await catchUp();
      for (const [run, reply] of [...replies]) await pass(run, reply);
      for (const [key, remark] of [...remarks]) await passOn(key, remark);
      for (const [run, note] of await recall()) {
        if (note.kind === "asked") await collect(run, note);
      }
      for (const [run, one] of [...tidies]) await tidy(run, one);
    },
  };
}
