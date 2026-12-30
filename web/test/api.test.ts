import { describe, expect, test } from "vitest";
import { createApi, freshKey } from "../src/api/api.ts";
import { order } from "./orders.ts";

const answering = (status: number, body: unknown) =>
  createApi(async () => Promise.resolve(new Response(JSON.stringify(body), { status })));

describe("和工厂说话", () => {
  test("读得懂的就用", async () => {
    expect(await answering(200, order(3)).order(3)).toEqual({ kind: "ok", value: order(3) });
  });

  test.each([401, 403])("回 %i 就是没有权限", async (status) => {
    expect(await answering(status, { code: "unauthorized", message: "先登录" }).me()).toEqual({
      kind: "outside",
    });
  });

  test("不同意的时候，把工厂的原话拿出来", async () => {
    const refused = answering(409, { code: "conflict", message: "这张订单正在做" });
    expect(await refused.command(1, "cmd-000000000000", { kind: "pause" })).toEqual({
      kind: "failed",
      reason: "这张订单正在做",
    });
  });

  test("回的不是约定的样子，就请人刷新", async () => {
    expect(await answering(200, { login: 3 }).me()).toMatchObject({ kind: "failed" });
    const page = createApi(async () => Promise.resolve(new Response("<html>", { status: 502 })));
    expect(await page.me()).toEqual({ kind: "failed", reason: "工厂回了 502" });
  });

  test("网断了不会抛出来", async () => {
    const offline = createApi(async () => Promise.reject(new Error("断了")));
    expect(await offline.orders()).toMatchObject({ kind: "failed" });
  });

  test("编号合规，也不重复", () => {
    const keys = Array.from({ length: 500 }, () => freshKey("order"));
    expect(new Set(keys).size).toBe(500);
    for (const key of keys) expect(key).toMatch(/^order-[a-z0-9]{12}$/u);
  });
});
