import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { host } from "./docker.ts";
import { parse } from "./commands.ts";
import { latest, resolveRelease } from "./github.ts";
import { update, readState, revision, WaitingForPlugins, type State } from "./rollout.ts";
import { record, report } from "./notice.ts";

const dir = ".a3-update";
function operate(db: DatabaseSync): string {
  db.exec("CREATE TABLE IF NOT EXISTS rollout (id INTEGER PRIMARY KEY CHECK (id=1), body TEXT NOT NULL)");
  const save = (state: State) => {
    db.prepare(
      "INSERT INTO rollout (id, body) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
    ).run(JSON.stringify(state));
  };
  const machine = host(dir, save, latest);
  const data = db.prepare("SELECT body FROM rollout WHERE id=1").get()?.["body"];
  const action = process.argv[2] ?? "status";
  if (action === "adopt") {
    if (data !== undefined) throw new Error("已经登记过，不能覆盖");
    const current = resolveRelease(revision(process.argv[3]), true);
    if (machine.live() !== current.digest) throw new Error("主线镜像与当前运行版本不同");
    machine.healthy([]);
    save({ kind: "ready", current });
    return "已核对原镜像，尚未切换服务";
  }
  if (typeof data !== "string") throw new Error("请先登记正在使用的主线版本");
  const state = readState(parse(data));
  if (action === "notice") return JSON.stringify(report(dir, state, machine.live(), latest));
  if (action === "status") {
    return JSON.stringify({
      kind: state.kind,
      revision: state.kind === "switching" ? state.to.revision : state.current.revision,
      live: machine.live(),
    });
  }
  if (action === "resume") {
    if (state.kind !== "held" || machine.live() !== state.current.digest)
      throw new Error("没有可以恢复的暂停记录");
    machine.healthy([]);
    save({ kind: "ready", current: state.current });
    return "已恢复，下次检查再更新";
  }
  if (action !== "apply" && action !== "rollback")
    throw new Error("请使用 status、notice、adopt、apply、rollback 或 resume");
  if (state.kind !== "ready" || action === "rollback") {
    if (state.kind === "switching") process.exitCode = 1;
    const result = update(machine, state);
    if (state.kind === "switching") record(dir, { kind: "restored", revision: state.from.revision });
    else if (state.kind === "ready" && state.previous)
      record(dir, { kind: "restored", revision: state.previous.revision });
    return result;
  }
  const head = latest();
  if (head === state.current.revision) {
    if (machine.live() !== state.current.digest) throw new Error("运行中的镜像与记录不符");
    return "当前版本已上线";
  }
  const target = resolveRelease(head);
  if (!target) return "等待主线构建完成";
  let result: string;
  try {
    result = update(machine, state, target);
  } catch (error) {
    if (error instanceof WaitingForPlugins) {
      record(dir, { kind: "waiting", revision: head, minimum: error.minimum, machines: error.machines });
      return error.message;
    }
    throw error;
  }
  record(
    dir,
    result === "新版已上线"
      ? { kind: "online", revision: head }
      : { kind: "restored", revision: state.current.revision },
  );
  if (result !== "新版已上线") process.exitCode = 1;
  return result + " " + target.revision;
}

function main() {
  process.umask(0o077);
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const lock = new DatabaseSync(join(dir, "lock.db"));
  try {
    lock.exec("BEGIN IMMEDIATE");
    const db = new DatabaseSync(join(dir, "state.db"));
    try {
      return operate(db);
    } finally {
      db.close();
    }
  } finally {
    lock.close();
  }
}

try {
  console.log(main());
} catch (error) {
  console.error(error instanceof Error ? error.message : "请核对自动更新记录");
  process.exitCode = 1;
}
