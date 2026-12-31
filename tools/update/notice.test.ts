import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "vitest";
import { message, record } from "./notice.ts";

test("升级通知只含核对过的字段，同一障碍不重复，已过期不发送", () => {
  const at = 200000000;
  const revision = "d".repeat(40);
  const data = { revision, kind: "waiting", machines: ["mac-1", "pc-2"], minimum: "0.16.0", at };
  const first = message({ ...data, private: "not-for-chat" }, at);
  expect(first?.text).toContain("mac-1、pc-2");
  expect(first?.text).not.toContain("not-for-chat");
  expect(first?.text).not.toContain("已上线");
  expect(message({ ...data, at: at + 100, machines: ["pc-2", "mac-1"] }, at + 100)).toEqual(first);
  expect(message(data, at + 36 * 60000)).toBeUndefined();
  for (const extra of [
    { machines: ["../bad"] },
    { minimum: "hello" },
    { kind: "text" },
    { revision: "main" },
  ])
    expect(() => message({ ...data, ...extra }, at)).toThrow();
});

test("主机按真实结果覆盖旧提醒，回退与上线不同", () => {
  const dir = mkdtempSync(join(tmpdir(), "a3-update-"));
  try {
    const revision = "a".repeat(40);
    const read = () => message(JSON.parse(readFileSync(join(dir, "notice.json"), "utf8")));
    record(dir, { revision, kind: "online" });
    const sent = read();
    expect(sent?.text).toContain("已上线");
    record(dir, { revision, kind: "restored" });
    expect(read()?.id).not.toBe(sent?.id);
    expect(read()?.text).toContain("已暂停");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
