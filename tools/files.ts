import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

export interface File {
  readonly path: string;
  readonly text: string;
}

const BINARY = /\.(png|jpe?g|webp|gif|ico|woff2?)$/u;

export function projectFiles(): readonly File[] {
  const listed = execFileSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], {
    encoding: "utf8",
  });
  const paths = [...new Set(listed.split("\0"))].filter((path) => path !== "" && !BINARY.test(path));
  return paths.flatMap((path) => {
    const text = readIfPresent(path);
    return text === undefined ? [] : [{ path, text }];
  });
}

export function finish(what: string, problems: readonly string[]): void {
  if (problems.length === 0) {
    console.log(`${what}：没有问题`);
    return;
  }
  console.error(`${what}：${problems.length} 处问题`);
  for (const problem of problems) console.error(`  ${problem}`);
  process.exitCode = 1;
}

export function lineOf(text: string, index: number): number {
  return text.slice(0, index).split("\n").length;
}

export function isMissing(error: unknown): boolean {
  return error instanceof Error && "code" in error && error.code === "ENOENT";
}

function readIfPresent(path: string): string | undefined {
  try {
    return readFileSync(path, "utf8");
  } catch (error) {
    if (isMissing(error)) return undefined;
    throw error;
  }
}
