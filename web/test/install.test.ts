import { expect, test } from "vitest";
import { STEPS, reached } from "../src/model/install.ts";

test("走到哪一步，前面的都算做完", () => {
  const shown = STEPS.map(({ id }) => reached(id, "login"));
  expect(shown).toEqual(["past", "past", "now", "later", "later"]);
  expect(STEPS.every(({ id }) => reached(id, "done") === "past")).toBe(true);
});
