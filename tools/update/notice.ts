import { createHash } from "node:crypto";
import { existsSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { field, revision, version, type State } from "./rollout.ts";
import { parse } from "./commands.ts";

type Notice = { readonly revision: string } & (
  | { readonly kind: "waiting"; readonly minimum: string; readonly machines: readonly string[] }
  | { readonly kind: "online" | "restored" }
);

export function record(dir: string, notice: Notice, at = Date.now()) {
  const path = join(dir, "notice.json");
  writeFileSync(path + ".tmp", JSON.stringify({ ...notice, at }), { mode: 0o600, flush: true });
  renameSync(path + ".tmp", path);
}

function names(value: unknown): string[] {
  if (!Array.isArray(value) || !value.length) throw new Error("缺少机器清单");
  return value
    .map((item: unknown) => {
      if (typeof item !== "string" || !/^[a-z0-9-]{1,32}$/u.test(item)) throw new Error("机器名不对");
      return item;
    })
    .sort();
}

export function message(data: unknown, now = Date.now()) {
  const at = field(data, "at");
  const kind = field(data, "kind");
  const sha = revision(field(data, "revision"));
  if (typeof at !== "number" || !Number.isSafeInteger(at) || at > now + 60_000)
    throw new Error("更新时间不对");
  const brief = "Server 和网页 " + sha.slice(0, 8);
  let text: string;
  if (kind === "waiting") {
    if (now - at > 35 * 60_000) return undefined;
    const minimum = field(data, "minimum");
    if (!version(minimum)) throw new Error("最低版本不对");
    const machines = names(field(data, "machines"));
    const shown = machines.slice(0, 20).join("、");
    const count = machines.length > 20 ? `等 ${machines.length} 台` : "";
    text = `${brief} 暂未更新。请核对 ${shown}${count} 是否在线，插件至少需要 ${minimum}。确认后主机会自动复查。`;
  } else if (kind === "online") text = brief + " 已上线，健康检查和机器重连核对通过。";
  else if (kind === "restored") text = brief + " 已恢复，自动更新已暂停，请检查主机。";
  else throw new Error("不认识的更新结果");
  const id =
    "host-" +
    createHash("sha256")
      .update(sha + " " + kind + " " + text)
      .digest("hex");
  return { id, text };
}

export function report(
  dir: string,
  state: State,
  live: string | undefined,
  latest: () => string,
  now = Date.now(),
) {
  const path = join(dir, "notice.json");
  if (!existsSync(path) || state.kind === "switching") return null;
  const data = parse(readFileSync(path, "utf8"));
  const note = message(data, now);
  if (!note || state.current.digest !== live) return null;
  const kind = field(data, "kind");
  const sha = field(data, "revision");
  if (kind === "waiting") {
    if (state.kind !== "ready" || sha === state.current.revision || sha !== latest()) return null;
  } else if (sha !== state.current.revision || (kind === "restored") !== (state.kind === "held")) return null;
  return { ...note, kind, at: field(data, "at"), revision: sha };
}
