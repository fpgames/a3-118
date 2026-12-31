import { spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";

const NAME = "a3-118-test-db";
const PORT = "55432";
const PASSWORD = "only-for-tests";
const URL = `postgres://postgres:${PASSWORD}@127.0.0.1:${PORT}/postgres`;
const TRIES = 60;
const PAUSE_MS = 500;

const root = resolve(import.meta.dirname, "../..");
const docker = (args: readonly string[], input?: string) =>
  spawnSync("docker", args, { encoding: "utf8", ...(input === undefined ? {} : { input }) });
const psql = (database: string, sql: string) =>
  docker(["exec", "-i", NAME, "psql", "-U", "postgres", "-v", "ON_ERROR_STOP=1", "-q", "-d", database], sql);
const pause = () => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, PAUSE_MS);

function ready(): boolean {
  return docker(["exec", NAME, "pg_isready", "-U", "postgres", "-h", "127.0.0.1"]).status === 0;
}

function sweep(): void {
  const unused = `SELECT format('DROP DATABASE IF EXISTS %I;', datname) FROM pg_database d WHERE datname LIKE 't\\_%'
    AND NOT EXISTS (SELECT FROM pg_stat_activity a WHERE a.datname = d.datname) \\gexec`;
  psql("postgres", unused);
}

function start(): void {
  if (ready()) {
    sweep();
    return;
  }
  docker(["rm", "-f", NAME]);
  const made = docker([
    ...["run", "-d", "--name", NAME, "-p", `127.0.0.1:${PORT}:5432`, "-e", `POSTGRES_PASSWORD=${PASSWORD}`],
    ...["--shm-size", "1g", "--tmpfs", "/var/lib/postgresql/data"],
    ...["postgres:17-alpine", "-c", "max_connections=300"],
  ]);
  if (made.status !== 0) throw new Error(`测试用的 Postgres 起不来：${made.stderr}`);
  for (let count = 0; count < TRIES && !ready(); count += 1) pause();
  if (!ready()) throw new Error("测试用的 Postgres 一直没有准备好");
}

function remember(): number {
  const [offline, migrations] = [join(root, "server/.sqlx"), join(root, "server/crates/store/migrations")];
  psql("postgres", "DROP DATABASE IF EXISTS a3_shape;");
  psql("postgres", "CREATE DATABASE a3_shape;");
  for (const file of readdirSync(migrations).toSorted()) {
    const applied = psql("a3_shape", readFileSync(join(migrations, file), "utf8"));
    if (applied.status !== 0) throw new Error(applied.stderr);
  }
  rmSync(offline, { recursive: true, force: true });
  mkdirSync(offline, { recursive: true });
  const env = {
    ...process.env,
    DATABASE_URL: URL.replace(/postgres$/u, "a3_shape"),
    SQLX_OFFLINE: "false",
    SQLX_OFFLINE_DIR: offline,
    CARGO_TARGET_DIR: join(root, "server/target/sqlx"),
  };
  const manifest = join(root, "server/Cargo.toml");
  spawnSync("cargo", ["clean", "-q", "-p", "a3-store", "--manifest-path", manifest], {
    stdio: "inherit",
    env,
  });
  const check = ["check", "-q", "-p", "a3-store", "--manifest-path", manifest];
  return spawnSync("cargo", check, { stdio: "inherit", env }).status ?? 1;
}

start();
const [command, ...rest] = process.argv.slice(2);
if (command === "--prepare") {
  process.exitCode = remember();
} else if (command !== undefined) {
  const env = { ...process.env, A3_TEST_DATABASE_URL: URL, SQLX_OFFLINE: "true" };
  process.exitCode = spawnSync(command, rest, { stdio: "inherit", env }).status ?? 1;
}
