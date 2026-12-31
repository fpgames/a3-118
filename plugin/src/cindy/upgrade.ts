import { z } from "zod";
import { upgradeText } from "../upgrade.ts";
import type { RawHost } from "./real.ts";

const saved = z.object({ ok: z.literal(true), content: z.string() });
const accepted = z.object({ ok: z.literal(true) });

export function upgradeNotifier(host: Pick<RawHost, "fs" | "send">, version: string) {
  const file = { root: "data", path: "upgrade-notice.json" };
  let last = "";
  let pending = Promise.resolve();
  return (server: string, minimum: string, required: boolean): Promise<void> => {
    const key = JSON.stringify([server, minimum, required]);
    pending = pending
      .then(async () => {
        if (last === key) return;
        const found = saved.safeParse(await host.fs({ ...file, op: "read" }).catch(() => undefined));
        if (found.success && found.data.content === key) {
          last = key;
          return;
        }
        const reply = await host.send({
          type: "notify",
          tone: "warning",
          text: upgradeText(version, minimum, required),
        });
        if (!accepted.safeParse(reply).success) throw new Error("Cindy 未接受升级提醒");
        last = key;
        if (!accepted.safeParse(await host.fs({ ...file, op: "write", content: key })).success)
          throw new Error("未记录升级提醒");
      })
      .catch(() => {
        console.warn("未能发送或保存升级提醒，请查看插件设置");
      });
    return pending;
  };
}
