import { parse, run } from "./commands.ts";
import { field, release, revision, version, type Release } from "./rollout.ts";

const repo = "fpgames/a3-118";
function api(path: string): unknown {
  return parse(run("gh", ["api", "repos/" + repo + "/" + path]));
}

export function latest(): string {
  return revision(field(api("commits/main"), "sha"));
}

export function verifyPlugin(plugin: string, info: unknown) {
  const assets = list(field(info, "assets")).filter(
    (a) => field(a, "name") === "a3-118-" + plugin + ".cindy",
  );
  const asset = assets[0];
  const digest = field(asset, "digest");
  const size = field(asset, "size");
  if (
    !version(plugin) ||
    field(info, "tag_name") !== "v" + plugin ||
    field(info, "draft") !== false ||
    field(info, "prerelease") !== false ||
    !field(info, "published_at") ||
    assets.length !== 1 ||
    field(asset, "state") !== "uploaded" ||
    typeof digest !== "string" ||
    !/^sha256:[a-f0-9]{64}$/u.test(digest) ||
    typeof size !== "number" ||
    size <= 0
  )
    throw new Error("等待正式插件安装包发布");
}

export function published(plugin: string) {
  verifyPlugin(plugin, api("releases/tags/v" + plugin));
}

function list(value: unknown): readonly unknown[] {
  if (!Array.isArray(value)) throw new Error("缺少检查记录");
  return value;
}

function id(value: unknown): string {
  const number = field(value, "id");
  if (typeof number !== "number" || !Number.isSafeInteger(number) || number <= 0) throw new Error("编号无效");
  return String(number);
}

export function imageJob(sha: string, workflow: unknown, jobs: unknown): string {
  if (
    field(workflow, "head_sha") !== sha ||
    field(workflow, "head_branch") !== "main" ||
    field(workflow, "event") !== "push" ||
    field(workflow, "path") !== ".github/workflows/check.yml" ||
    field(field(workflow, "repository"), "full_name") !== repo ||
    field(workflow, "conclusion") !== "success" ||
    field(workflow, "status") !== "completed"
  )
    throw new Error("需要主线提交的成功构建");
  const rows = list(field(jobs, "jobs"));
  if (
    rows.length !== field(jobs, "total_count") ||
    rows.some(
      (j) =>
        field(j, "head_sha") !== sha ||
        field(j, "conclusion") !== "success" ||
        field(j, "run_id") !== field(workflow, "id"),
    )
  )
    throw new Error("构建记录不完整");
  const named = (name: string) => rows.filter((j) => field(j, "name") === name);
  const images = named("image");
  if (named("check").length !== 1 || images.length !== 1) throw new Error("没有唯一的检查和镜像");
  return id(images[0]);
}

export function pushed(sha: string, log: string): string {
  const lines = log
    .split("\n")
    .filter((line) => line.includes('Run docker push "$IMAGE"') && line.includes(sha + ": digest: "));
  const digest = lines[0]?.match(/: digest: (sha256:[0-9a-f]{64}) size: [0-9]+\s*$/u)?.[1];
  if (lines.length !== 1 || !digest) throw new Error("没有找到本次主线推送的唯一镜像摘要");
  return digest;
}

function file(path: string, sha: string): unknown {
  return parse(
    run("gh", [
      "api",
      "-H",
      "Accept: application/vnd.github.raw+json",
      "repos/" + repo + "/contents/" + path + "?ref=" + sha,
    ]),
  );
}

export function resolveRelease(commit: string, adopt: true): Release;
export function resolveRelease(commit: string): Release | undefined;
export function resolveRelease(commit: string, adopt = false): Release | undefined {
  const sha = revision(commit);
  const runs = api("actions/workflows/check.yml/runs?event=push&branch=main&head_sha=" + sha + "&per_page=1");
  const workflow = list(field(runs, "workflow_runs"))[0];
  if (!adopt && (workflow === undefined || field(workflow, "status") !== "completed")) return undefined;
  const runId = id(workflow);
  const job = imageJob(sha, workflow, api("actions/runs/" + runId + "/jobs?filter=latest&per_page=100"));
  const digest = pushed(sha, run("gh", ["run", "view", runId, "-R", repo, "--job", job, "--log"]));
  const store = list(api("contents/server/crates/store?ref=" + sha));
  const migrations = store.find((row) => field(row, "name") === "migrations" && field(row, "type") === "dir");
  const hasPolicy = list(api("contents/deploy?ref=" + sha)).some(
    (row) => field(row, "name") === "compatibility.json",
  );
  const policy = hasPolicy ? file("deploy/compatibility.json", sha) : undefined;
  if (!policy && !adopt) throw new Error("这个主线版本未声明兼容性，保留现状");
  return release({
    revision: sha,
    digest,
    migrations: field(migrations, "sha"),
    plugin: field(file("plugin/ghost.json", sha), "version"),
    minimumPlugin: hasPolicy ? field(policy, "minimumPlugin") : null,
    protocol: hasPolicy ? field(policy, "protocol") : 1,
    storage: hasPolicy ? field(policy, "storage") : 1,
  });
}
