import { closeSync, fsyncSync, openSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parse, run, type Options } from "./commands.ts";
import { field, type Host, type Release } from "./rollout.ts";
import { published } from "./github.ts";

const image = "ghcr.io/fpgames/a3-118-server@";
const pg = "postgres:17-alpine";
const docker = (args: readonly string[], opts?: Options) => run("docker", args, opts);
const compose = (args: readonly string[], opts?: Options) =>
  docker(["compose", "--env-file", ".env", "-f", "compose.yaml", ...args], opts);
function container() {
  const id = compose(["ps", "-a", "-q", "server"]);
  if (id !== "" && !/^[a-f0-9]{64}$/u.test(id)) throw new Error("请核对唯一的 Server 实例");
  return id;
}
function inspect(id: string, format: string) {
  return docker(["inspect", "--format", format, id]);
}
export function live() {
  const id = container();
  if (!id) return undefined;
  const current = inspect(id, "{{.Image}}");
  const tags = parse(docker(["image", "inspect", "--format", "{{json .RepoDigests}}", current]));
  if (Array.isArray(tags)) {
    const own = tags.filter((t): t is string => typeof t === "string" && t.startsWith(image));
    if (own.length === 1 && own[0]) return own[0].slice(image.length);
  }
  throw new Error("无法确认当前镜像摘要");
}

function onlineMachines() {
  const address = compose(["port", "server", "8118"]);
  if (!/^127\.0\.0\.1:\d+$/u.test(address)) throw new Error("请把服务端口绑定在本机");
  const read = (path: string) =>
    run("curl", ["--noproxy", "*", "--max-time", "5", "-fsS", "http://" + address + path], { timeout: 7000 });
  if (read("/healthz") !== "ok" || !read("/").toLowerCase().includes("<html"))
    throw new Error("Server 或网页未就绪");
  const lines = docker(["exec", container(), "a3-118", "machines"], { timeout: 7000 });
  return lines === ""
    ? []
    : lines.split(/\r?\n/u).flatMap((line) => {
        const [name, status, ...other] = line.split("\t");
        if (!name || other.length > 0 || (status !== "在线" && status !== "不在线"))
          throw new Error("未能确认机器状态");
        return status === "在线" ? [name] : [];
      });
}
function healthy(wanted: readonly string[]) {
  const end = Date.now() + 90_000;
  for (let tries = 0; tries < 40 && Date.now() < end; tries++) {
    try {
      const names = onlineMachines();
      if (wanted.every((n) => names.includes(n))) return names;
    } catch {
      if (Date.now() >= end) break;
    }
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, Math.min(3000, 500 * (tries + 1)));
  }
  throw new Error("服务检查或机器重连超时");
}
function database(id: string) {
  const env = parse(inspect(id, "{{json .Config.Env}}"));
  const key = "A3_DATABASE_URL=";
  if (!Array.isArray(env)) throw new Error("找不到数据库");
  const entry: unknown = env.find((x) => typeof x === "string" && x.startsWith(key));
  const config = field(
    field(field(parse(compose(["config", "--format", "json"])), "services"), "server"),
    "environment",
  );
  if (typeof entry !== "string" || entry.slice(key.length) !== field(config, "A3_DATABASE_URL"))
    throw new Error("数据库配置有变化");
  try {
    const url = new URL(entry.slice(key.length));
    const fields = [
      url.hostname,
      url.port || "5432",
      decodeURIComponent(url.username),
      decodeURIComponent(url.password),
      decodeURIComponent(url.pathname.slice(1)),
    ];
    if (
      !["postgres:", "postgresql:"].includes(url.protocol) ||
      url.search ||
      url.hash ||
      fields.some((x) => !x || /[\r\n\0]/u.test(x))
    )
      throw new Error();
    return fields.join("\n") + "\n";
  } catch {
    throw new Error("请使用标准的专用 Postgres 连接地址");
  }
}

function backup(dir: string) {
  const id = container();
  const input = database(id);
  const dest = join(dir, "before-" + Date.now().toString() + ".dump");
  const path = dest + ".part";
  const output = openSync(path, "wx", 0o600);
  try {
    const script =
      'for key in PGHOST PGPORT PGUSER PGPASSWORD PGDATABASE; do IFS= read -r value; export "$key=$value"; done; exec pg_dump -Fc --no-owner';
    docker(
      ["run", "--pull", "never", "--rm", "-i", "--network", "container:" + id, pg, "sh", "-ec", script],
      { input, out: output, timeout: 300_000 },
    );
    fsyncSync(output);
  } finally {
    closeSync(output);
  }
  const file = openSync(path, "r");
  try {
    const contents = docker(
      ["run", "--pull", "never", "--rm", "-i", "--network", "none", pg, "pg_restore", "--list"],
      { stdin: file, timeout: 60_000 },
    );
    if (!["orders", "runs", "events"].every((table) => contents.includes("TABLE DATA public " + table + " ")))
      throw new Error("备份里缺少订单或执行记录");
  } finally {
    closeSync(file);
  }
  renameSync(path, dest);
}
function prepare(target: Release) {
  const ref = image + target.digest;
  try {
    docker(["image", "inspect", "--format", "{{.Id}}", ref]);
  } catch {
    docker(["pull", ref], { timeout: 180_000 });
  }
  docker(["run", "--pull", "never", "--network", "none", "--rm", ref, "--version"]);
}
export function host(dir: string, save: Host["save"], latest: Host["latest"]): Host {
  return {
    live,
    published,
    plugins: (minimum) =>
      parse(docker(["exec", container(), "a3-118", "machines", "--prepare-plugin", minimum])),
    healthy,
    prepare,
    backup: () => {
      backup(dir);
    },
    save,
    latest,
    start(target) {
      const ref = image + target.digest;
      const env = { A3_IMAGE: ref };
      const service = field(
        field(parse(compose(["config", "--format", "json"], { env })), "services"),
        "server",
      );
      if (field(service, "image") !== ref) throw new Error("Compose 不接受指定镜像");
      compose(["up", "-d", "--no-deps", "--no-build", "--pull", "never", "--force-recreate", "server"], {
        env,
        timeout: 120_000,
      });
      const pin = join(dir, "active.env");
      writeFileSync(pin + ".tmp", "A3_IMAGE=" + ref + "\n", { mode: 0o600, flush: true });
      renameSync(pin + ".tmp", pin);
    },
  };
}
