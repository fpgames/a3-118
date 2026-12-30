import { posix } from "node:path";
import { lineOf, type File } from "../files.ts";

const LINK = /!?\[[^\]\n]*\]\((?<target>[^)\s]+)\)/gu;
const FENCE = /^(?<mark>~~~|```)(?<language>\w*)\n(?<body>[\s\S]*?)^\k<mark>$/gmu;
const SKILLS = ".agents/skills";
const HEADING = /^#{1,6} (?<title>.+)$/gmu;

export function checkDocs(files: readonly File[], exists: (path: string) => boolean): readonly string[] {
  const docs = files.filter(({ path }) => path.endsWith(".md"));
  const texts = new Map(docs.map(({ path, text }) => [path, text]));
  return [
    ...docs.flatMap((doc) => checkLinks(doc, texts, exists)),
    ...docs.flatMap(checkExamples),
    ...checkIndexes(files, texts),
  ];
}

function checkLinks(
  { path, text }: File,
  texts: ReadonlyMap<string, string>,
  exists: (path: string) => boolean,
): readonly string[] {
  const prose = text.replaceAll(FENCE, (block) => block.replaceAll(/[^\n]/gu, " "));
  return [...prose.matchAll(LINK)].flatMap((match) => {
    const target = match.groups?.["target"] ?? "";
    if (/^(?:https?:|mailto:)/u.test(target)) return [];
    const [file = "", anchor] = target.split("#");
    const where = `${path}:${lineOf(prose, match.index)}`;
    const full = file === "" ? path : posix.normalize(posix.join(posix.dirname(path), decodeURI(file)));
    if (!exists(full)) return [`${where} 链接打不开：${target}`];
    if (anchor === undefined) return [];
    const linked = texts.get(full);
    if (linked === undefined) return [`${where} 只能链接到 Markdown 里的标题：${target}`];
    return anchors(linked).has(decodeURIComponent(anchor)) ? [] : [`${where} 没有这个标题：${target}`];
  });
}

export function anchors(text: string): ReadonlySet<string> {
  const seen = new Map<string, number>();
  const found = new Set<string>();
  for (const match of text.replaceAll(FENCE, "").matchAll(HEADING)) {
    const base = (match.groups?.["title"] ?? "")
      .trim()
      .toLowerCase()
      .replaceAll(/[^\p{L}\p{N}\s_-]/gu, "")
      .replaceAll(/\s/gu, "-");
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    found.add(count === 0 ? base : `${base}-${count}`);
  }
  return found;
}

function checkExamples({ path, text }: File): readonly string[] {
  return [...text.matchAll(FENCE)].flatMap((match) => {
    if (match.groups?.["language"] !== "json") return [];
    try {
      JSON.parse(match.groups["body"] ?? "");
      return [];
    } catch (error) {
      return [`${path}:${lineOf(text, match.index)} JSON 示例写错了：${String(error)}`];
    }
  });
}

function checkIndexes(files: readonly File[], texts: ReadonlyMap<string, string>): readonly string[] {
  const inside = (parent: string) =>
    new Set(
      files.flatMap(({ path }) => {
        const [name, ...rest] = path.startsWith(`${parent}/`) ? path.slice(parent.length + 1).split("/") : [];
        return name === undefined || rest.length === 0 ? [] : [name];
      }),
    );
  const listed = (index: string, names: Iterable<string>, link: (name: string) => string) => {
    const text = texts.get(index) ?? "";
    return [...names].flatMap((name) => (text.includes(link(name)) ? [] : [`${index} 漏了 ${link(name)}`]));
  };
  const modules = files.flatMap(({ path }) => (/^[^/]+\/INDEX\.md$/u.test(path) ? [path] : []));
  const docs = files.flatMap(({ path }) => (path.startsWith("docs/") && path.endsWith(".md") ? [path] : []));
  const shelves = new Set(docs.map((path) => posix.dirname(path)).filter((shelf) => shelf !== "docs"));
  return [
    ...docs
      .filter((path) => posix.dirname(path) === "docs")
      .map((path) => `${path} 没有放进目录，放到用得着它的那个目录里`),
    ...listed("AGENTS.md", shelves, (shelf) => `(${shelf}/INDEX.md)`),
    ...[...shelves].flatMap((shelf) => {
      const names = docs.filter((path) => posix.dirname(path) === shelf).map((path) => posix.basename(path));
      const others = names.filter((name) => name !== "INDEX.md");
      return listed(`${shelf}/INDEX.md`, others, (name) => `(${name})`);
    }),
    ...listed("AGENTS.md", inside(SKILLS), (name) => `(${SKILLS}/${name}/SKILL.md)`),
    ...listed("AGENTS.md", modules, (path) => path),
    ...listed("server/INDEX.md", inside("server/crates"), (name) => `crates/${name}`),
    ...listed("plugin/INDEX.md", inside("plugin/src"), (name) => `src/${name}`),
    ...listed("tools/INDEX.md", inside("tools"), (name) => `${name}/`),
  ];
}
