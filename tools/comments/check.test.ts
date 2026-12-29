import { expect, test } from "vitest";
import { checkComments } from "./check.ts";

const check = (path: string, text: string) => checkComments([{ path, text }]);

test("行首和行尾的注释都能发现", () => {
  const slashes = "/".repeat(2);
  expect(check("a.rs", `fn a() {}\n    ${slashes}/ 说明\nlet b = 1; ${slashes} 说明`)).toEqual([
    "a.rs:2 有注释",
    "a.rs:3 有注释",
  ]);
  expect(check("a.css", ["/", "* 说明 */"].join(""))).toHaveLength(1);
});

test("网址、文档和生成的文件不算", () => {
  expect(check("a.ts", 'const url = "https://a3-118.example.com";')).toEqual([]);
  expect(check("a.md", "/".repeat(2))).toEqual([]);
  expect(check("src/generated/a.ts", `${"/".repeat(2)} 说明`)).toEqual([]);
});
