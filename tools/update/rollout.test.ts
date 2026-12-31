import { expect, test } from "vitest";
import {
  checkMachines,
  readState,
  release,
  update,
  WaitingForPlugins,
  type Host,
  type Release,
  type State,
} from "./rollout.ts";

const original = release({
  revision: "a".repeat(40),
  digest: "sha256:" + "1".repeat(64),
  migrations: "c".repeat(40),
  storage: 1,
  protocol: 1,
  plugin: "0.13.0",
  minimumPlugin: null,
});
const next = release({
  ...original,
  revision: "b".repeat(40),
  digest: "sha256:" + "2".repeat(64),
  plugin: "0.14.0",
});
const initial: State = { kind: "ready", current: original };

class Trial implements Host {
  published() {
    this.steps.push("published");
  }
  plugins(): unknown {
    return [];
  }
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

const modern = { ...next, minimumPlugin: "0.14.0" };
const ok = { machine: "one", online: true, version: "0.14.0", needed: true };
test("最低版本必须明确，按数字比较，不把缺失、预发布和离线当通过", () => {
  for (const minimumPlugin of [undefined, "1.0.0", "0.14", "0.14.0-beta", "0.014.0", 0])
    expect(() => release({ ...next, minimumPlugin })).toThrow();
  for (const version of ["0.9.99", "0.14.0-beta", "bad", "0.014.0", undefined, null, "4294967296.0.0"])
    expect(() => {
      checkMachines([{ ...ok, version }], "0.14.0");
    }).toThrow(WaitingForPlugins);
  expect(() => {
    checkMachines([{ ...ok, online: false }], "0.14.0");
  }).toThrow(WaitingForPlugins);
  expect(() => {
    checkMachines([ok, ok], "0.14.0");
  }).toThrow();
  expect(() => {
    checkMachines([{}], "0.14.0");
  }).toThrow();
  checkMachines(
    [
      ok,
      { ...ok, machine: "two", version: "0.100.0" },
      { ...ok, machine: "three", needed: false, online: false },
    ],
    "0.14.0",
  );
});

test("安装包未发布、清单读取失败或机器版本过低，都不备份或切换", () => {
  const host = new Trial();
  host.published = () => {
    throw new Error("未发布");
  };
  expect(() => update(host, initial, modern)).toThrow("未发布");
  host.published = () => {
    host.steps.push("published");
  };
  host.plugins = () => {
    throw new Error("未取到");
  };
  expect(() => update(host, initial, modern)).toThrow("未取到");
  host.plugins = () => [{ ...ok, version: "0.13.0" }];
  expect(() => update(host, initial, modern)).toThrow(WaitingForPlugins);
  expect(host.steps).toEqual(["published", "published"]);
});

test("备份后复核，重连后再核对。切换后版本不符就退回，满足要求才上线", () => {
  for (const changed of [2, 3, 4]) {
    const host = new Trial();
    let times = 0;
    host.plugins = () => [++times === changed ? { ...ok, version: null } : ok];
    if (changed === 2) expect(() => update(host, initial, modern)).toThrow(WaitingForPlugins);
    else expect(update(host, initial, modern)).toContain(changed === 3 ? "已退回" : "已上线");
    expect(host.current).toBe(changed === 4 ? modern : original);
    expect(host.steps.includes("start 0.14.0")).toBe(changed !== 2);
  }
});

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
