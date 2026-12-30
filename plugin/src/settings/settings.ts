import { z } from "zod";
import { CHANNEL, Message } from "../channel.ts";

z.config({ jitless: true });

const CONNECTION = "server";
const Saved = z.array(
  z.object({ key: z.string(), connections: z.array(z.object({ id: z.string(), host: z.string() })) }),
);
const Outcome = z.object({ ok: z.boolean(), error: z.string().optional() });

const REASONS: Readonly<Record<string, string>> = {
  INVALID_HOST: "地址只填域名，不带 https:// 和斜杠",
  INVALID_TOKEN: "接入码不能为空",
  CONFIRM_DENIED: "刚才没有允许连接这个地址",
};

const element = <T extends HTMLElement>(id: string, type: new () => T): T => {
  const found = document.getElementById(id);
  if (!(found instanceof type)) throw new Error(`设置页里没有 ${id}`);
  return found;
};

const form = element("form", HTMLFormElement);
const host = element("host", HTMLInputElement);
const token = element("token", HTMLInputElement);
const connect = element("connect", HTMLButtonElement);
const connected = element("connected", HTMLDivElement);
const server = element("server", HTMLSpanElement);
const disconnect = element("disconnect", HTMLButtonElement);
const status = element("status", HTMLParagraphElement);
const channel = new BroadcastChannel(CHANNEL);

let connection: string | undefined;

async function refresh(): Promise<void> {
  const saved = Saved.parse(await (await fetch("/connections")).json());
  const current = saved.find(({ key }) => key === CONNECTION)?.connections[0];
  connection = current?.id;
  form.hidden = current !== undefined;
  connected.hidden = current === undefined;
  server.textContent = current?.host ?? "";
  if (!current) status.textContent = "在工厂的「机器」页加一台机器，把地址和接入码填到这里";
  channel.postMessage({ type: "ask" } satisfies Message);
}

async function save(): Promise<void> {
  connect.disabled = true;
  status.textContent = "正在连接，Cindy 会先问你是否允许";
  try {
    const body = JSON.stringify({ host: host.value.trim(), token: token.value });
    const response = await fetch(`/connections/${CONNECTION}`, { method: "POST", body });
    const outcome = Outcome.parse(await response.json());
    if (outcome.ok) {
      token.value = "";
      await refresh();
    } else {
      status.textContent = REASONS[outcome.error ?? ""] ?? `没有存下来：${outcome.error ?? response.status}`;
    }
  } finally {
    connect.disabled = false;
  }
}

async function remove(): Promise<void> {
  if (connection === undefined) return;
  await fetch(`/connections/${CONNECTION}/${encodeURIComponent(connection)}`, { method: "DELETE" });
  await refresh();
}

function show(message: Message): void {
  if (message.type !== "state" || connection === undefined) return;
  const { state } = message;
  switch (state.kind) {
    case "unset":
    case "connecting":
      status.textContent = "正在连接";
      return;
    case "online":
      status.textContent = `已连上，这台机器叫 ${state.machine}`;
      return;
    case "offline":
      status.textContent = `没连上，会自动再试。${state.reason}`;
      return;
  }
}

const run = (action: () => Promise<void>): void => {
  action().catch((error: unknown) => {
    status.textContent = `出错了：${String(error)}`;
  });
};

channel.onmessage = ({ data }: MessageEvent<unknown>) => {
  const message = Message.safeParse(data);
  if (message.success) show(message.data);
};
form.addEventListener("submit", (event) => {
  event.preventDefault();
  run(save);
});
disconnect.addEventListener("click", () => {
  run(remove);
});
run(refresh);
