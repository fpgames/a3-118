import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { manifestIn, run } from "./git.ts";

export const BRANCH = "plugin";
const MARK = "market.json";

export interface Shelved {
  readonly path: string;
  readonly content: Buffer;
}

export function shelf(id: string, files: readonly Shelved[]): readonly Shelved[] {
  const source = `plugins/${id}`;
  const text = (path: string, value: unknown): Shelved => ({
    path,
    content: Buffer.from(`${JSON.stringify(value, undefined, 2)}\n`),
  });
  return [
    text(".agents/plugins/marketplace.json", { name: id, plugins: [{ name: id, source }] }),
    text(`${source}/${MARK}`, { renews: true }),
    ...files.map(({ path, content }) => ({ path: `${source}/${path}`, content })),
  ];
}

export function filesIn(folder: string): readonly Shelved[] {
  const found = readdirSync(folder, { recursive: true, withFileTypes: true }).filter((one) => one.isFile());
  return found.map((one) => {
    const file = join(one.parentPath, one.name);
    return { path: relative(folder, file).split(sep).join("/"), content: readFileSync(file) };
  });
}

export function offered(repo: string, id: string): string {
  const path = `repos/${repo}/contents/plugins/${id}/ghost.json?ref=${BRANCH}`;
  try {
    return manifestIn(run("gh", ["api", path, "-H", "Accept: application/vnd.github.raw"])).version;
  } catch (error) {
    if (String(error).includes("404")) return "";
    throw error;
  }
}

export function offer(repo: string, version: string, shelved: readonly Shelved[]): void {
  const api = `repos/${repo}/git`;
  const send = (method: string, path: string, body: unknown): string => {
    const asked = ["api", "-X", method, `${api}/${path}`, "--input", "-", "--jq", ".sha"];
    return run("gh", asked, { input: JSON.stringify(body) });
  };
  const tree = shelved.map(({ path, content }) => {
    const sha = send("POST", "blobs", { encoding: "base64", content: content.toString("base64") });
    return { path, mode: "100644", type: "blob", sha };
  });
  const message = `插件 ${version}`;
  const sha = send("POST", "commits", { message, tree: send("POST", "trees", { tree }), parents: [] });
  const ref = `refs/heads/${BRANCH}`;
  const known = run("gh", ["api", `${api}/matching-refs/heads/${BRANCH}`, "--jq", ".[].ref"]).split("\n");
  if (known.includes(ref)) send("PATCH", ref, { sha, force: true });
  else send("POST", "refs", { ref, sha });
}
