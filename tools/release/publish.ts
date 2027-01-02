import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { checkVersion } from "./check.ts";
import { changeSince, manifestAt, manifestIn, run } from "./git.ts";
import { BRANCH, filesIn, offer, offered, shelf } from "./market.ts";

run("git", ["fetch", "--quiet", "--tags", "origin", "main"]);
const head = run("git", ["rev-parse", "FETCH_HEAD"]);
const { id, version, githubRelease: repo } = manifestAt(head);
const tag = `v${version}`;
const isTrial = process.argv.includes("--dry-run");
const gh = (...args: readonly string[]): string => run("gh", args);

console.log(step());
if (repo !== "" && !isTrial && isReleased()) console.log(shelve());

function step(): string {
  if (repo === "") return "主线的插件还没写更新来源，先不发布";
  return isReleased() ? settled() : publish();
}

function shelve(): string {
  if (offered(repo, id) === version) return `市场里已经是 ${version}`;
  const room = mkdtempSync(join(tmpdir(), "a3-118-market-"));
  try {
    const name = `${id}-${version}.cindy`;
    gh("release", "download", tag, "-R", repo, "--pattern", name, "--dir", room);
    const asked = ["--json", "assets", "--jq", `.assets[] | select(.name == "${name}") | .digest`];
    const digest = `sha256:${createHash("sha256")
      .update(readFileSync(join(room, name)))
      .digest("hex")}`;
    if (gh("release", "view", tag, "-R", repo, ...asked) !== digest)
      throw new Error(`下载的 ${name} 和发布的不一样，先不放进市场`);
    const dist = join(room, "dist");
    run("unzip", ["-q", join(room, name), "-d", dist]);
    offer(repo, version, shelf(id, filesIn(dist)));
    return `${version} 放进了市场，在 ${BRANCH} 分支`;
  } finally {
    rmSync(room, { recursive: true, force: true });
  }
}

function isReleased(): boolean {
  const tags = gh(
    "release",
    "list",
    "-R",
    repo,
    "--limit",
    "100",
    "--json",
    "tagName",
    "--jq",
    ".[].tagName",
  );
  return tags.split("\n").includes(tag);
}

function settled(): string {
  const problems = checkVersion(changeSince(tag, head));
  if (problems.length > 0) throw new Error(problems.join("\n"));
  return `没有新版本，最新是 ${tag}`;
}

function publish(): string {
  const wanted = ["--workflow", "check.yml", "--event", "push", "--commit", head, "--limit", "1"];
  const shown = ["--json", "databaseId,conclusion", "--jq", ".[] | [.databaseId, .conclusion] | @tsv"];
  const [check = "", conclusion = ""] = gh("run", "list", "-R", repo, ...wanted, ...shown).split("\t");
  if (conclusion === "") return `${tag} 等主线的检查跑完`;
  if (conclusion !== "success") throw new Error(`${tag} 发不了，主线的检查没过`);
  const room = mkdtempSync(join(tmpdir(), "a3-118-release-"));
  try {
    const dist = join(room, "dist");
    gh("run", "download", check, "-R", repo, "--name", "plugin", "--dir", dist);
    const built = manifestIn(readFileSync(join(dist, "ghost.json"), "utf8")).version;
    if (built !== version) throw new Error(`检查里打好的是 ${built}，不是 ${version}`);
    const name = `${id}-${version}.cindy`;
    const file = join(room, name);
    run("zip", ["-q", "-X", "-D", "-r", file, "."], { cwd: dist });
    if (isTrial) return `演练，${name} 打好了，没有发布`;
    const about = ["--target", head, "--title", `插件 ${version}`, "--generate-notes"];
    const url = gh("release", "create", tag, file, "-R", repo, ...about);
    const asked = ["--json", "assets", "--jq", `.assets[] | select(.name == "${name}") | .digest`];
    const uploaded = gh("release", "view", tag, "-R", repo, ...asked);
    const digest = `sha256:${createHash("sha256").update(readFileSync(file)).digest("hex")}`;
    if (uploaded !== digest) {
      gh("release", "delete", tag, "-R", repo, "--yes", "--cleanup-tag");
      throw new Error(`${tag} 传上去的包和本地的不一样，撤掉了，下次重发`);
    }
    return `发布了 ${tag}。${url}`;
  } finally {
    rmSync(room, { recursive: true, force: true });
  }
}
