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
      "README.md": "[设计](docs/A.md#怎么-做) [自己](#开头) [外面](https://example.com/x)\n\n# 开头",
      "docs/A.md": "## 怎么 做？\n\n[回去](../README.md)",
    }),
  ).toEqual([]);
});

test("坏掉的链接、标题和示例会指出在哪", () => {
  expect(
    check({
      "docs/A.md": '# A\n\n[没有](B.md)\n[没标题](#不存在)\n\n~~~json\n{ "a": }\n~~~\n',
    }),
  ).toEqual([
    "docs/A.md:3 链接打不开：B.md",
    "docs/A.md:4 没有这个标题：#不存在",
    expect.stringContaining("docs/A.md:6 JSON 示例写错了"),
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
