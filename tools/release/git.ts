import { execFileSync } from "node:child_process";
import type { Change } from "./check.ts";

const MANIFEST = "plugin/ghost.json";

export interface Manifest {
  readonly id: string;
  readonly version: string;
  readonly githubRelease: string;
}

export interface Surroundings {
  readonly cwd?: string;
  readonly input?: string;
}

export function run(command: string, args: readonly string[], about: Surroundings = {}): string {
  return execFileSync(command, args, { encoding: "utf8", ...about }).trim();
}

export function changeSince(from: string, to: string): Change {
  const paths = run("git", ["diff", "--name-only", from, to]).split("\n");
  return { paths, before: manifestAt(from).version, after: manifestAt(to).version };
}

export function manifestAt(commit: string): Manifest {
  return manifestIn(run("git", ["show", `${commit}:${MANIFEST}`]));
}

export function manifestIn(text: string): Manifest {
  const value: unknown = JSON.parse(text);
  const read = (name: string): string => {
    const found: unknown = typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined;
    return typeof found === "string" ? found : "";
  };
  return { id: read("id"), version: read("version"), githubRelease: read("githubRelease") };
}
