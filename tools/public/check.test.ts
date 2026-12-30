import { expect, test } from "vitest";
import { checkPublic } from "./check.ts";

const check = (text: string, words: readonly string[] = []) => checkPublic([{ path: "a.md", text }], words);

const join = (...parts: readonly string[]) => parts.join("");

test.each([
  ["GitHub 密钥", join("ghp", "_", "a".repeat(36))],
  ["GitHub 密钥", join("github", "_pat_", "a".repeat(30))],
  ["私钥", join("-----BEGIN RSA ", "PRIVATE KEY-----")],
  ["模型服务密钥", join("sk", "-", "a".repeat(40))],
  ["云服务密钥", join("AK", "IA", "A1".repeat(8))],
  ["云服务密钥", join("LT", "AI5t", "A1b2".repeat(5))],
  ["写死的口令", join("A3_FILES_KEY_SECRET", "=", "b".repeat(30))],
  ["写死的口令", join("A3_ADMIN_TOKEN", "=", "b".repeat(32))],
  ["写死的口令", join("A3_GITHUB_SIGN_KEY", "=", "b".repeat(32))],
  ["写死的口令", join("A3_MACHINES", "=mac=", "b".repeat(32))],
  ["写死的口令", join("A3_LOGIN_SECRET", "=", "b".repeat(40))],
  ["数据库的口令", join("postgres", "://factory:", "b".repeat(24), "@db/factory")],
  ["本机路径", join("C:", "\\Users\\someone")],
  ["本机路径", join("D:", "/work/thing")],
  ["本机路径", join("/Us", "ers/someone/code")],
  ["真实的 IP 地址", join("10.", "1.2.3")],
  ["内网域名", join("git.", "internal")],
])("拦下%s", (what, text) => {
  expect(check(`第一行\n写着 ${text} 的`)).toEqual([`a.md:2 有${what}`]);
});

test("云服务官方文档里的示例密钥可以写", () => {
  expect(check(join("AK", "IAIOSFODNN7EXAMPLE"))).toEqual([]);
});

test("例子和本机地址可以写", () => {
  const fine =
    "https://a3-118.example.com 127.0.0.1:8118 0.0.0.0 192.0.2.7 版本 1.98.1 时间 12:30/天 cindy://x";
  expect(check(fine)).toEqual([]);
});

test("本机词表里的词不分大小写都拦，不把词写出来", () => {
  expect(check("在 Secret-Game 里", ["secret-game"])).toEqual(["a.md:1 有本机词表里的词"]);
  expect(check("readIfPresent", ["pres"])).toEqual([]);
  expect(checkPublic([{ path: "secret-game.md", text: "" }], ["Secret-Game"])).toHaveLength(1);
});
