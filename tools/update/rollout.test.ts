import { expect, test } from "vitest";
import { readState, release, update, type Host, type Release, type State } from "./rollout.ts";

const original = release({
  revision: "a".repeat(40),
  digest: "sha256:" + "1".repeat(64),
  migrations: "c".repeat(40),
  storage: 1,
  protocol: 1,
  plugin: "0.13.0",
});
const next = release({
  ...original,
  revision: "b".repeat(40),
  digest: "sha256:" + "2".repeat(64),
  plugin: "0.14.0",
});
const initial: State = { kind: "ready", current: original };

class Trial implements Host {
  current: Release = original;
  saved: State = initial;
  head = next.revision;
  online = true;
  goodBackup = true;
  readonly steps: string[] = [];
  live() {
    return this.current.digest;
  }
  latest() {
    return this.head;
  }
  prepare(target: Release) {
    this.steps.push("pull " + target.plugin);
  }
  backup() {
    if (!this.goodBackup) throw new Error("备份失败");
    this.steps.push("backup");
  }
  healthy(online: readonly string[]) {
    if (this.current === next && !this.online && online.includes("one")) throw new Error("机器未重连");
    return ["one"];
  }
  start(target: Release) {
    this.steps.push("start " + target.plugin);
    this.current = target;
  }
  save(state: State) {
    this.steps.push(state.kind);
    this.saved = readState(JSON.parse(JSON.stringify(state)));
  }
}

test("先留备份和切换记录，成功后同一版本不再动", () => {
  const host = new Trial();
  expect(update(host, initial, next)).toBe("新版已上线");
  expect(update(host, host.saved, next)).toBe("当前版本已上线");
  expect(host.steps).toEqual(["pull 0.14.0", "pull 0.13.0", "backup", "switching", "start 0.14.0", "ready"]);
  expect(update(host, host.saved)).toContain("已退回");
  expect(host.current).toEqual(original);
  expect(update(host, host.saved, next)).toContain("暂停中");
});

test("有机器未重连就换回原镜像，暂停后不重复更新", () => {
  const host = new Trial();
  host.online = false;
  expect(update(host, initial, next)).toContain("已退回");
  expect(host.current).toEqual(original);
  expect(host.steps.slice(-3)).toEqual(["start 0.14.0", "start 0.13.0", "held"]);
});

test("切换未完成，重启后按记录恢复，不碰别的镜像", () => {
  const host = new Trial();
  host.current = next;
  const pending: State = { kind: "switching", from: original, to: next, online: ["one"] };
  expect(update(host, pending)).toContain("已退回");
  host.current = { ...next, digest: "sha256:" + "3".repeat(64) };
  expect(() => update(host, pending)).toThrow("现场镜像");
});

test("数据库迁移、存储格式、通讯版本、重发同一提交换包都会拦下", () => {
  for (const change of [
    { storage: 2 },
    { protocol: 2 },
    { migrations: "e".repeat(40) },
    { revision: original.revision },
  ]) {
    const host = new Trial();
    expect(() => update(host, initial, { ...next, ...change })).toThrow();
    expect(host.steps).toEqual([]);
  }
  for (const change of [
    { digest: "latest" },
    { revision: "main" },
    { plugin: "" },
    { storage: null },
    { protocol: 0 },
  ]) {
    expect(() => release({ ...next, ...change })).toThrow();
  }
});

test("备份失败、主线前进或容器被人换过，不切换", () => {
  const host = new Trial();
  host.goodBackup = false;
  expect(() => update(host, initial, next)).toThrow("备份失败");
  host.goodBackup = true;
  host.head = "f".repeat(40);
  expect(() => update(host, initial, next)).toThrow("版本已变");
  host.current = next;
  expect(() => update(host, initial, next)).toThrow("记录不符");
  expect(host.saved).toEqual(initial);
});
