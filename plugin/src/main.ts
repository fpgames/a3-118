import { z } from "zod";
import { CHANNEL, Message } from "./channel.ts";
import { realCindy, type RawCindy } from "./cindy/real.ts";
import { createLink, type LinkState } from "./link/link.ts";
import { createMachine } from "./roles/machine.ts";

declare const cindy: RawCindy;

const RECOVER_MS = 5_000;

z.config({ jitless: true });

const channel = new BroadcastChannel(CHANNEL);
const tell = (state: LinkState): void => {
  channel.postMessage({ type: "state", state } satisfies Message);
};
const sleep = (ms: number): Promise<void> => new Promise((done) => setTimeout(done, ms));
const nowMs = (): number => Date.now();

const host = realCindy(cindy, (path, init) => fetch(path, init));
const link = createLink({ cindy: host, nowMs, sleep, report: tell });
const machine = createMachine({ cindy: host, link, nowMs });

channel.onmessage = ({ data }: MessageEvent<unknown>) => {
  const message = Message.safeParse(data);
  if (message.success && message.data.type === "ask") tell(link.state());
};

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
