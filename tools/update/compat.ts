import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { manifestIn } from "../release/git.ts";
import { revision, field, meets, version } from "./rollout.ts";
import { parse, run } from "./commands.ts";

function baseline(): string | undefined {
  const path = process.env["GITHUB_EVENT_PATH"];
  if (process.env["GITHUB_ACTIONS"] !== "true")
    return process.argv[2] === undefined ? undefined : revision(process.argv[2]);
  if (!path) throw new Error("缺少本次检查对应的主线版本");
  const event = parse(readFileSync(path, "utf8"));
  const from =
    process.env["GITHUB_EVENT_NAME"] === "pull_request"
      ? field(field(field(event, "pull_request"), "base"), "sha")
      : field(event, "before");
  const commit = revision(from);
  run("git", ["fetch", "--no-tags", "--depth=1", "origin", commit], { timeout: 90_000 });
  return commit;
}
const program = process.platform === "win32" ? "a3-118.exe" : "a3-118";
const target = resolve("server/target");
const current = join(target, "debug", program);
const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith("A3_")));
function check(command: string, args: readonly string[]) {
  const result = spawnSync(command, args, {
    env: { ...env, SQLX_OFFLINE: "true" },
    stdio: "inherit",
    timeout: 600_000,
  });
  if (result.status !== 0) throw new Error(command + " 兼容检查失败");
}
function suite(dir: string, binary: string) {
  const plugin = join(dir, "plugin");
  const version = manifestIn(readFileSync(join(plugin, "ghost.json"), "utf8")).version;
  const path = join(plugin, "test", "server.test.ts");
  const test = readFileSync(path, "utf8");
  const using = test
    .replace(/^const PROGRAM = .*$/mu, "const PROGRAM = " + JSON.stringify(binary) + ";")
    .replace(/version: "[0-9]+\.[0-9]+\.[0-9]+"/u, 'version: "' + version + '"');
  if (
    !existsSync(binary) ||
    !using.includes(JSON.stringify(binary)) ||
    !using.includes('version: "' + version + '"') ||
    !version
  )
    throw new Error("未找到真实 Server 或对应版本的插件测试入口");
  writeFileSync(path, using);
}
function compare(room: string, base: string) {
  const work = room.replaceAll("\\", "/");
  const archive = join(room, "source.tar");
  const sources: readonly [string, string, string[]][] = [
    ["before", base, ["plugin", "server", "deploy"]],
    ["after", "HEAD", ["plugin"]],
  ];
  for (const [name, commit, paths] of sources) {
    const dir = join(room, name);
    mkdirSync(dir);
    run("git", ["archive", "--format=tar", "-o", archive, commit, ...paths]);
    run("tar", ["-xf", archive, "-C", dir]);
  }
  const old = join(room, "before");
  const policy = parse(readFileSync("deploy/compatibility.json", "utf8"));
  const minimum = field(policy, "minimumPlugin");
  const before = manifestIn(readFileSync(join(old, "plugin", "ghost.json"), "utf8")).version;
  const after = manifestIn(readFileSync("plugin/ghost.json", "utf8")).version;
  if (
    !version(after) ||
    (minimum !== null && (!version(minimum) || !meets(before, minimum) || !meets(after, minimum)))
  )
    throw new Error("先发布兼容新旧 Server 的过渡插件，再提高最低版本");
  const previous = join(target, "compat");
  check("cargo", [
    "build",
    "--locked",
    "--manifest-path",
    join(old, "server", "Cargo.toml"),
    "--target-dir",
    previous,
    "--bin",
    "a3-118",
  ]);
  suite(old, current);
  suite(join(room, "after"), join(previous, "debug", program));
  const config = join(room, "vitest.config.ts");
  writeFileSync(
    config,
    'export default {test:{include:["' + work + '/*/plugin/test/server.test.ts"],fileParallelism:false}};',
  );
  check(process.execPath, [
    "node_modules/vitest/vitest.mjs",
    "run",
    "--config",
    config,
    "--reporter=verbose",
  ]);
}
const base = baseline();
if (base === undefined) {
  console.log("跨版本测试在 GitHub 检查里执行。本机可用 npm run check:compat -- <主线提交> 复验。");
} else {
  mkdirSync("artifacts", { recursive: true });
  const room = mkdtempSync("artifacts/compat-");
  try {
    compare(room, base);
  } finally {
    rmSync(room, { recursive: true, force: true });
  }
}
