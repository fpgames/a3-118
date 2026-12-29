import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { format } from "prettier";
import { generate } from "./generate.ts";

const TARGET = "plugin/src/generated/protocol.ts";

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
  writeFileSync(TARGET, fresh);
  console.log(`写好了 ${TARGET}`);
} else if (readFileSync(TARGET, "utf8") === fresh) {
  console.log("接口类型是最新的");
} else {
  console.error(`${TARGET} 和 Server 对不上，运行 npm run types`);
  process.exitCode = 1;
}
