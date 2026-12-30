import { expect, test } from "vitest";
import { anchors, checkDocs } from "./check.ts";

const check = (files: Record<string, string>) =>
  checkDocs(
    Object.entries(files).map(([path, text]) => ({ path, text })),
    (path) => path in files,
  );

test("链接和标题都在就没有问题", () => {
  expect(
    check({
      "README.md": "[设计](design/A.md#怎么-做) [自己](#开头) [外面](https://example.com/x)\n\n# 开头",
      "design/A.md": "## 怎么 做？\n\n[回去](../README.md)",
    }),
  ).toEqual([]);
});

test("坏掉的链接、标题和示例会指出在哪", () => {
  expect(
    check({
      "design/A.md": '# A\n\n[没有](B.md)\n[没标题](#不存在)\n\n~~~json\n{ "a": }\n~~~\n',
    }),
  ).toEqual([
    "design/A.md:3 链接打不开：B.md",
    "design/A.md:4 没有这个标题：#不存在",
    expect.stringContaining("design/A.md:6 JSON 示例写错了"),
  ]);
});

test("代码块里的内容不当成链接", () => {
  expect(check({ "A.md": "```\n[x](nothing.md)\n```\n" })).toEqual([]);
});

test("同名标题按 GitHub 的办法编号", () => {
  expect([...anchors("# 计划\n## 计划\n## `code` 和 A/B")]).toEqual(["计划", "计划-1", "code-和-ab"]);
});

test("新加的模块没写进索引会被发现", () => {
  expect(
    check({
      "AGENTS.md": "[server](server/INDEX.md)",
      "server/INDEX.md": "[core](crates/core)",
      "server/crates/core/src/lib.rs": "",
      "server/crates/store/src/lib.rs": "",
      "web/INDEX.md": "",
      "crates/core": "",
      "server/crates/core": "",
    }),
  ).toEqual(["AGENTS.md 漏了 web/INDEX.md", "server/INDEX.md 漏了 crates/store"]);
});

test("文档都放进目录并写进索引就没有问题", () => {
  expect(
    check({
      "AGENTS.md": "[技术](docs/tech/INDEX.md) [dev](.agents/skills/dev/SKILL.md)",
      "docs/tech/INDEX.md": "[rust](rust.md)",
      "docs/tech/rust.md": "",
      "docs/images/cover.png": "",
      ".agents/skills/dev/SKILL.md": "",
    }),
  ).toEqual([]);
});

test("文档没写进索引、没放进目录，Skill 没写进入口，都会被发现", () => {
  expect(
    check({
      "AGENTS.md": "技术在 docs/tech",
      "docs/LOOSE.md": "",
      "docs/tech/INDEX.md": "rust.md",
      "docs/tech/rust.md": "",
      "docs/plan/foundation.md": "",
      ".agents/skills/ui/SKILL.md": "",
    }),
  ).toEqual([
    "docs/LOOSE.md 没有放进目录，放到用得着它的那个目录里",
    "AGENTS.md 漏了 (docs/tech/INDEX.md)",
    "AGENTS.md 漏了 (docs/plan/INDEX.md)",
    "docs/tech/INDEX.md 漏了 (rust.md)",
    "docs/plan/INDEX.md 漏了 (foundation.md)",
    "AGENTS.md 漏了 (.agents/skills/ui/SKILL.md)",
  ]);
});
