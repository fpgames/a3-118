import { expect, test } from "vitest";
import { imageJob, pushed } from "./github.ts";

const sha = "a".repeat(40);
const run = {
  id: 12,
  head_sha: sha,
  head_branch: "main",
  event: "push",
  path: ".github/workflows/check.yml",
  repository: { full_name: "fpgames/a3-118" },
  status: "completed",
  conclusion: "success",
};
const jobs = ["check", "image"].map((name, index) => ({
  name,
  id: index + 15,
  run_id: 12,
  head_sha: sha,
  conclusion: "success",
}));

test("只接受指定提交的主线构建和配套的两个检查", () => {
  const both = { total_count: 2, jobs };
  expect(imageJob(sha, run, both)).toBe("16");
  for (const change of [
    { event: "pull_request" },
    { head_branch: "elsewhere" },
    { head_sha: "b".repeat(40) },
    { conclusion: "failure" },
    { repository: { full_name: "other/repo" } },
  ]) {
    expect(() => imageJob(sha, { ...run, ...change }, both)).toThrow();
  }
  expect(() => imageJob(sha, run, { ...both, total_count: 3 })).toThrow();
  for (const change of [{ head_sha: "other" }, { run_id: 11 }, { name: "check" }, { conclusion: "skipped" }])
    expect(() => imageJob(sha, run, { ...both, jobs: [jobs[0], { ...jobs[1], ...change }] })).toThrow();
});

test("只认这次推送返回的唯一摘要", () => {
  const digest = "sha256:" + "f".repeat(64);
  const line =
    'image\tRun docker push "$IMAGE"\t2026-01-01T00:00:00Z ' + sha + ": digest: " + digest + " size: 1234";
  expect(pushed(sha, line)).toBe(digest);
  expect(() => pushed(sha, line + "\n" + line)).toThrow();
  expect(() => pushed(sha, line.replace(sha, "other"))).toThrow();
  expect(() => pushed(sha, line.replace("docker push", "docker build"))).toThrow();
});
