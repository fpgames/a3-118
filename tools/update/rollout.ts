export interface Release {
  readonly revision: string;
  readonly digest: string;
  readonly migrations: string;
  readonly protocol: number;
  readonly storage: number;
  readonly plugin: string;
  readonly minimumPlugin: string | null;
}

export function version(value: unknown): value is string {
  return (
    typeof value === "string" &&
    /^(?:0|[1-9]\d{0,9})(?:\.(?:0|[1-9]\d{0,9})){2}$/u.test(value) &&
    value.split(".").every((part) => Number(part) <= 4294967295)
  );
}

export function meets(actual: unknown, minimum: string): boolean {
  if (!version(actual) || !version(minimum)) return false;
  const wanted = minimum.split(".").map(Number);
  for (const [i, part] of actual.split(".").entries()) {
    const delta = Number(part) - Number(wanted[i]);
    if (delta !== 0) return delta > 0;
  }
  return true;
}

export class WaitingForPlugins extends Error {
  readonly machines: readonly string[];
  readonly minimum: string;
  constructor(minimum: string, machines: readonly string[]) {
    super(`等待接单机器连上并更新到插件 ${minimum} 或更新版本，共 ${machines.length} 台`);
    this.minimum = minimum;
    this.machines = machines;
  }
}

export function checkMachines(data: unknown, minimum: string) {
  if (!Array.isArray(data) || !version(minimum)) throw new Error("缺少机器版本清单");
  const names = new Set<string>();
  const waiting: string[] = [];
  for (const row of data) {
    const name = field(row, "machine");
    const online = field(row, "online");
    const needed = field(row, "needed");
    if (
      typeof name !== "string" ||
      !/^[a-z0-9-]{1,32}$/u.test(name) ||
      names.has(name) ||
      typeof online !== "boolean" ||
      typeof needed !== "boolean"
    )
      throw new Error("机器清单不完整");
    names.add(name);
    if (needed && (!online || !meets(field(row, "version"), minimum))) waiting.push(name);
  }
  if (waiting.length) throw new WaitingForPlugins(minimum, waiting.sort());
}

export function field(value: unknown, key: string): unknown {
  return typeof value === "object" && value !== null ? Reflect.get(value, key) : undefined;
}

export function revision(value: unknown): string {
  if (typeof value !== "string" || !/^[0-9a-f]{40}$/u.test(value)) throw new Error("缺少完整的提交编号");
  return value;
}

export function release(value: unknown): Release {
  const digest = field(value, "digest");
  const plugin = field(value, "plugin");
  const protocol = field(value, "protocol");
  const storage = field(value, "storage");
  if (typeof digest !== "string" || !/^sha256:[a-f0-9]{64}$/u.test(digest)) throw new Error("镜像摘要不对");
  if (!version(plugin)) throw new Error("插件版本不对");
  const minimumPlugin = field(value, "minimumPlugin");
  if (minimumPlugin !== null && (!version(minimumPlugin) || !meets(plugin, minimumPlugin)))
    throw new Error("最低插件版本缺失、错误或超过随附版本");
  if (typeof protocol !== "number" || !Number.isSafeInteger(protocol) || protocol < 1)
    throw new Error("通讯版本不对");
  if (typeof storage !== "number" || !Number.isSafeInteger(storage) || storage < 1)
    throw new Error("存储版本不对");
  return {
    revision: revision(field(value, "revision")),
    digest,
    plugin,
    minimumPlugin,
    protocol,
    storage,
    migrations: revision(field(value, "migrations")),
  };
}

interface Ready {
  readonly kind: "ready";
  readonly current: Release;
  readonly previous?: Release;
}
interface Switching {
  readonly kind: "switching";
  readonly from: Release;
  readonly to: Release;
  readonly online: readonly string[];
}
interface Held {
  readonly kind: "held";
  readonly current: Release;
  readonly rejected: Release;
}
export type State = Ready | Switching | Held;

export function readState(value: unknown): State {
  const kind = field(value, "kind");
  if (kind === "switching") {
    const online: unknown = field(value, "online");
    if (!Array.isArray(online) || !online.every((item): item is string => typeof item === "string"))
      throw new Error("缺少更新前的机器记录");
    return { kind, from: release(field(value, "from")), to: release(field(value, "to")), online };
  }
  const current = release(field(value, "current"));
  if (kind === "held") return { kind, current, rejected: release(field(value, "rejected")) };
  if (kind !== "ready") throw new Error("未知更新状态");
  const previous = field(value, "previous");
  return previous === undefined ? { kind, current } : { kind, current, previous: release(previous) };
}

export interface Host {
  plugins(minimum: string): unknown;
  published(plugin: string): void;
  live(): string | undefined;
  healthy(online: readonly string[]): readonly string[];
  prepare(target: Release): void;
  backup(): void;
  latest(): string;
  save(state: State): void;
  start(target: Release): void;
}

function restore(host: Host, action: Switching): string {
  const live = host.live();
  if (live !== undefined && live !== action.from.digest && live !== action.to.digest)
    throw new Error("现场镜像已改变，暂停退回");
  host.start(action.from);
  if (host.live() !== action.from.digest) throw new Error("退回未完成，需人工检查");
  host.save({ kind: "held", current: action.from, rejected: action.to });
  host.healthy(action.online);
  return "已退回，暂停自动更新";
}

export function update(host: Host, state: State, target?: Release): string {
  if (state.kind === "switching") return restore(host, state);
  if (state.kind === "held") return "暂停中，需管理员恢复";
  const from = state.current;
  if (host.live() !== from.digest) throw new Error("运行中的镜像与记录不符");
  const to = target ?? state.previous;
  if (!to) throw new Error("没有可以退回的版本");
  if (to.revision === from.revision) {
    if (from.digest !== to.digest) throw new Error("同一个提交的镜像摘要变了");
    return "当前版本已上线";
  }
  if (from.protocol !== to.protocol || from.storage !== to.storage || from.migrations !== to.migrations)
    throw new Error("通讯、存储或数据库结构变化，需人工升级");
  const verify = () => {
    if (to.minimumPlugin !== null) checkMachines(host.plugins(to.minimumPlugin), to.minimumPlugin);
  };
  if (target && to.minimumPlugin !== null) host.published(to.plugin);
  verify();
  host.prepare(to);
  host.prepare(from);
  host.backup();
  const online = host.healthy([]);
  verify();
  if (host.live() !== from.digest || (target && host.latest() !== to.revision))
    throw new Error("备份期间版本已变，取消切换");
  const action: Switching = { kind: "switching", from, to, online };
  host.save(action);
  try {
    host.start(to);
    if (host.live() !== to.digest) throw new Error("镜像不符");
    host.healthy(online);
    verify();
  } catch {
    return restore(host, action);
  }
  if (!target) {
    host.save({ kind: "held", current: to, rejected: from });
    return "已退回，暂停自动更新";
  }
  host.save({ kind: "ready", current: to, previous: from });
  return "新版已上线";
}
