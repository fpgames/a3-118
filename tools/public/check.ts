import { lineOf, type File } from "../files.ts";

interface Rule {
  readonly what: string;
  readonly pattern: RegExp;
  readonly allow?: (found: string) => boolean;
}

const HARMLESS_ADDRESS = /^(?:127\.0\.0\.1|0\.0\.0\.0|192\.0\.2\.\d+|198\.51\.100\.\d+|203\.0\.113\.\d+)$/u;

const RULES: readonly Rule[] = [
  { what: "GitHub 密钥", pattern: /\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_\w{20,})/gu },
  { what: "私钥", pattern: /-----BEGIN [A-Z ]*PRIVATE KEY-----/gu },
  { what: "云服务密钥", pattern: /\b(?:AKIA|ASIA|LTAI|AKID)(?![A-Za-z0-9]*EXAMPLE\b)[A-Za-z0-9]{12,}/gu },
  { what: "模型服务密钥", pattern: /\bsk-[A-Za-z0-9_-]{20,}/gu },
  {
    what: "写死的口令",
    pattern:
      /\bA3_(?:ADMIN_TOKEN|MACHINES|FILES_KEY_SECRET|GITHUB_TOKEN|GITHUB_SIGN_KEY|LOGIN_SECRET)=["']?(?:\w+=)?[A-Za-z0-9+/_-]{16,}/gu,
  },
  {
    what: "数据库的口令",
    pattern: /postgres(?:ql)?:\/\/\w+:(?!only-for-tests@)[A-Za-z0-9+/_-]{12,}@/gu,
  },
  { what: "本机路径", pattern: /(?:\b[A-Za-z]:[\\/](?![\\/])[\w.-]+|\/(?:Users|home)\/[\w.-]+)/gu },
  {
    what: "真实的 IP 地址",
    pattern: /(?<![\w.])(?:\d{1,3}\.){3}\d{1,3}(?![\w.])/gu,
    allow: (found) => HARMLESS_ADDRESS.test(found),
  },
  { what: "内网域名", pattern: /\b[\w-]+\.(?:internal|lan|corp|intranet)\b/gu },
];

export function checkPublic(files: readonly File[], privateWords: readonly string[]): readonly string[] {
  const words = privateWords.map((word) => ({
    what: "本机词表里的词",
    pattern: new RegExp(`(?<![A-Za-z0-9])${RegExp.escape(word)}(?![A-Za-z0-9])`, "giu"),
  }));
  return files.flatMap(({ path, text }) =>
    [...RULES, ...words].flatMap(({ what, pattern, ...rule }: Rule) => [
      ...(path.search(pattern) >= 0 ? [`${path} 文件名里有${what}`] : []),
      ...[...text.matchAll(pattern)]
        .filter(([found]) => rule.allow?.(found) !== true)
        .map((match) => `${path}:${lineOf(text, match.index)} 有${what}`),
    ]),
  );
}
