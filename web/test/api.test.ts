import { describe, expect, test } from "vitest";
import { createApi, freshKey, why } from "../src/api/api.ts";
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

  test("只有管理员能改的，说清楚，不当成没登录", async () => {
    const writer = answering(403, { code: "admin_only", message: "只有仓库的管理员能改" });
    const refused = await writer.admit("K7QF-2M9D", "win-1");
    expect(refused).toEqual({ kind: "failed", reason: "只有仓库的管理员能改" });
    expect(refused.kind === "failed" && why(refused)).toBe("只有仓库的管理员能改");
    expect(why({ kind: "outside" })).toContain("重新登录");
  });

  test("机器页看全厂的在办订单和网络情况，缺少回执的机器也留着，请求可以中止", async () => {
    const controller = new AbortController();
    const job = {
      repo: "someone/game",
      order: 3,
      title: "调整跳跃",
      step: "验收",
      since_ms: 10,
      prompted: true,
    };
    const common = { online: true, tuning: { enabled: true, slots: 1 }, projects: [], doing: [job] };
    const rows = [
      { ...common, machine: "east", network: { reconnects: 2, round_trip_ms: 71, disconnected_at_ms: 5 } },
      { ...common, machine: "west", network: { reconnects: 0 } },
    ];
    const api = createApi(async (path, init) => {
      expect(path).toBe("/v1/topology");
      expect(init?.signal).toBe(controller.signal);
      expect(init?.cache).toBe("no-store");
      return Promise.resolve(new Response(JSON.stringify(rows)));
    }, "someone/game");
    expect(await api.topology(controller.signal)).toEqual({ kind: "ok", value: rows });
    expect(await answering(403, {}).topology(controller.signal)).toEqual({ kind: "outside" });
  });

  test("改设置用 PUT，移除用 DELETE，名字里的怪字符转义过", async () => {
    const asked: string[] = [];
    const api = createApi(async (path, init) => {
      asked.push(
        `${init?.method ?? "GET"} ${new Request(new URL(typeof path === "string" ? path : "", "http://x")).url.slice(8)}`,
      );
      return Promise.resolve(new Response(JSON.stringify({ receipt: "applied" })));
    });
    await api.tune("mac-7", { enabled: true, slots: 1 });
    await api.remove("a/b");
    await api.accept(7);
    await api.withdraw(7);
    expect(asked).toEqual([
      "PUT /v1/machines/mac-7",
      "DELETE /v1/machines/a%2Fb",
      "POST /v1/workshop/proposals/7",
      "DELETE /v1/workshop/proposals/7",
    ]);
  });

  test("写明了项目，看的和改的都在那个项目里", async () => {
    const asked: string[] = [];
    const send: typeof fetch = async (path) => {
      asked.push(typeof path === "string" ? path : "");
      return Promise.resolve(new Response("{}"));
    };
    const api = createApi(send, "someone/tool");
    await api.orders();
    await api.order(7);
    await api.workshop();
    await api.skill("write");
    await api.accept(3);
    await api.machines();
    await api.tune("mac-7", { enabled: true, slots: 1 });
    expect(asked.every((path) => path.startsWith("/v1/projects/someone/tool/"))).toBe(true);
    asked.length = 0;
    await api.projects();
    await api.knocks();
    await api.remove("mac-7");
    expect(asked).toEqual(["/v1/projects", "/v1/knocks", "/v1/machines/mac-7"]);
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
