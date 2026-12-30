import type { File } from "../files.ts";

const CODE = /\.(?:rs|tsx?|js|css|html)$/u;
const COMMENT = /^\s*(?:\/\/|\/\*|<!--)|(?:^|[\s;{},)])\/\/ /u;

export function checkComments(files: readonly File[]): readonly string[] {
  return files
    .filter(({ path }) => CODE.test(path) && !path.includes("/generated/"))
    .flatMap(({ path, text }) =>
      text.split("\n").flatMap((line, index) => (COMMENT.test(line) ? [`${path}:${index + 1} 有注释`] : [])),
    );
}
