import { z } from "zod";
import { CHANNEL, Message } from "./channel.ts";
import { realCindy, type RawHost } from "./cindy/real.ts";
import { upgradeNotifier } from "./cindy/upgrade.ts";
import { createHttpLink } from "./link/http.ts";
import type { LinkState } from "./link/link.ts";
import { useTool, type Push, type Save } from "./roles/hand-in.ts";
import { createMachine } from "./roles/machine.ts";

declare const cindy: RawHost;
declare const VERSION: string;

const RECOVER_MS = 5_000;
const ToolCall = z.object({
  type: z.literal("tool-call"),
  callId: z.string(),
  tool: z.string(),
  args: z.unknown(),
});
const Context = z.object({ session_context: z.object({ session_id: z.string() }) });

z.config({ jitless: true });

const channel = new BroadcastChannel(CHANNEL);
const notify = upgradeNotifier(cindy, VERSION);
const tell = (state: LinkState): void => {
  channel.postMessage({ type: "state", state } satisfies Message);
  if ("minimum" in state && state.minimum) void notify(state.server, state.minimum, state.kind === "offline");
};
const sleep = (ms: number): Promise<void> => new Promise((done) => setTimeout(done, ms));
const nowMs = (): number => Date.now();

const host = realCindy(cindy, (path, init) => fetch(path, init));
const link = createHttpLink({
  version: VERSION,
  random: Math.random,
  cindy: host,
  nowMs,
  sleep,
  report: tell,
});
const machine = createMachine({ cindy: host, link, nowMs });

channel.onmessage = ({ data }: MessageEvent<unknown>) => {
  const message = Message.safeParse(data);
  if (message.success && message.data.type === "ask") tell(link.state());
};

async function answer({ callId, tool, args }: z.infer<typeof ToolCall>): Promise<void> {
  const context = Context.safeParse(args);
  const session = context.success ? context.data.session_context.session_id : undefined;
  if (session && !(await machine.permits(session, tool, args))) {
    await cindy.send({
      type: "tool-result",
      callId,
      ok: false,
      message: "独立评审只读取本次材料，请直接回复报告",
    });
    return;
  }
  const { inspect, sheet, wait, asking, settled, alive } = machine;
  const save: Save = async (url, ticket, name) => {
    await cindy.send({ type: "tool-progress", callId });
    return host.saveFile(callId, url, ticket, name);
  };
  const push: Push = (run, session, ticket) => link.code(run, callId, session, ticket);
  const needs = { link, session, save, push, inspect, sheet, wait, asking, settled, alive };
  const reply = await useTool(needs, tool, args).catch((error: unknown) => {
    console.error(`${tool} 出错了`, error);
    return { ok: false, message: "插件出错了，再试一次" };
  });
  await cindy.send({ type: "tool-result", callId, ...reply });
}

cindy.onHostMessage((message) => {
  const call = ToolCall.safeParse(message);
  if (call.success) void answer(call.data).catch(console.error);
});

async function work(): Promise<never> {
  for (;;) {
    try {
      await machine.step();
    } catch (error) {
      console.error("这一轮没做完，稍后再来", error);
      await sleep(RECOVER_MS);
    }
  }
}

void work();
