import { expect, test } from "vitest";
import { checkVersion } from "./check.ts";

const same = { before: "0.1.0", after: "0.1.0" };

test("改了会装到别人电脑上的东西，就要改版本号", () => {
  expect(checkVersion({ paths: ["plugin/src/main.ts"], ...same })).toHaveLength(2);
  expect(checkVersion({ paths: ["icon.png"], ...same })).toHaveLength(2);
  expect(checkVersion({ paths: ["plugin/src/main.ts"], before: "0.1.0", after: "0.1.1" })).toEqual([]);
});

test("只改说明、用例和别的地方，不用改", () => {
  const paths = [
    "plugin/INDEX.md",
    "plugin/test/real.test.ts",
    "plugin/src/generated/protocol.ts",
    "web/a.ts",
  ];
  expect(checkVersion({ paths, ...same })).toEqual([]);
});
