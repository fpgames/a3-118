import { expect, test } from "vitest";
import { upgradeNotifier } from "../src/cindy/upgrade.ts";

test("同一工厂相同的预告只提醒一次，重启也记得，强制升级时再提醒", async () => {
  const texts: unknown[] = [];
  let content: unknown;
  const host = {
    fs: (arg: Readonly<Record<string, unknown>>) => {
      if (arg["op"] === "write") content = arg["content"];
      return Promise.resolve({ ok: true, content });
    },
    send: (arg: Readonly<Record<string, unknown>>) => {
      texts.push(arg["text"]);
      return Promise.resolve({ ok: true });
    },
  };
  const send = upgradeNotifier(host, "0.15.0");
  await Promise.all([send("example.com", "0.16.0", false), send("example.com", "0.16.0", false)]);
  const again = upgradeNotifier(host, "0.15.0");
  await again("example.com", "0.16.0", false);
  expect(texts).toHaveLength(1);
  expect(texts[0]).toContain("手上的任务可以继续");
  await again("example.com", "0.16.0", true);
  expect(texts[1]).toContain("已暂停");
  expect(texts[1]).toContain("0.15.0，至少需要 0.16.0");
  await again("elsewhere.example.com", "0.16.0", true);
  expect(texts).toHaveLength(3);
});
