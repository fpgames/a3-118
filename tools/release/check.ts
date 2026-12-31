const QUIET = ["plugin/test/", "plugin/INDEX.md", "plugin/src/generated/"];

export interface Change {
  readonly paths: readonly string[];
  readonly before: string;
  readonly after: string;
}

export function checkVersion({ paths, before, after }: Change): readonly string[] {
  if (before !== after) return [];
  const changed = paths.filter(isShipped);
  if (changed.length === 0) return [];
  const rule = `改了插件，版本号还是 ${after}。不改 plugin/ghost.json 里的版本号就不会发布，装过的人收不到`;
  return [rule, ...changed];
}

function isShipped(path: string): boolean {
  if (QUIET.some((quiet) => path.startsWith(quiet))) return false;
  return path.startsWith("plugin/") || path === "icon.png";
}
