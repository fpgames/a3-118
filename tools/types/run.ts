import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { format } from "prettier";
import { generate } from "./generate.ts";

const TARGETS = ["plugin/src/generated/protocol.ts", "web/src/generated/protocol.ts"];

const schema: unknown = JSON.parse(
  execFileSync(
    "cargo",
    [
      "run",
      "--quiet",
      "--locked",
      "--manifest-path",
      "server/Cargo.toml",
      "-p",
      "a3-protocol",
      "--example",
      "schema",
    ],
    { encoding: "utf8" },
  ),
);
const fresh = await format(generate(schema), { parser: "typescript", printWidth: 110 });

if (process.argv.includes("--write")) {
  for (const target of TARGETS) writeFileSync(target, fresh);
  console.log(`写好了 ${TARGETS.join("、")}`);
} else {
  const stale = TARGETS.filter((target) => !existsSync(target) || readFileSync(target, "utf8") !== fresh);
  if (stale.length === 0) console.log("接口类型是最新的");
  else {
    console.error(`${stale.join("、")} 和 Server 对不上，运行 npm run types`);
    process.exitCode = 1;
  }
}
