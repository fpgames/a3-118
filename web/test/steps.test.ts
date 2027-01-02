import { expect, test } from "vitest";
import { freeName } from "../src/model/factory.ts";
import { BEGIN, INSTALL, begin, reached } from "../src/model/steps.ts";

test("走到哪一步，前面的都算做完", () => {
  const shown = INSTALL.map(({ id }) => reached(INSTALL, id, "login"));
  expect(shown).toEqual(["past", "past", "now", "later", "later"]);
  expect(INSTALL.every(({ id }) => reached(INSTALL, id, "done") === "past")).toBe(true);
});

test("先接电脑，再加项目", () => {
  expect([begin(0), begin(2)]).toEqual(["machine", "project"]);
  expect(BEGIN.map(({ id }) => reached(BEGIN, id, "order"))).toEqual(["past", "past", "now"]);
});

test("新机器先给一个没人用的名字", () => {
  expect(freeName([])).toBe("pc-1");
  expect(freeName(["pc-1", "studio-2", "pc-3"])).toBe("pc-2");
});
