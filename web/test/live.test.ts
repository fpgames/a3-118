import { describe, expect, test } from "vitest";
import type { Answer } from "../src/api/api.ts";
import { createLive, type Hearing, type Inside, type LiveNeeds } from "../src/api/live.ts";
import type { OrderView } from "../src/generated/protocol.ts";
import { PIPELINE, order } from "./orders.ts";

const outside = { kind: "outside" } as const;
const failed = { kind: "failed", reason: "连不上" } as const;
const ok = <T>(value: T): Answer<T> => ({ kind: "ok", value });
const news = (seq: number, number: number): string =>
  JSON.stringify({ seq, order: number, at_ms: 0, news: { kind: "queued", step: "sketch" } });
const pass = async (ms: number): Promise<void> =>
  new Promise((done) => {
    setTimeout(done, ms);
  });
const settle = async (): Promise<void> => pass(30);

function world(orders: OrderView[]) {
  const server = new Map(orders.map((one) => [one.number, one]));
  const later: (() => void)[] = [];
  const asked: number[] = [];
  let hearing: Hearing | undefined;
  let state: "fine" | "down" | "out" = "fine";
  let closed = 0;
  let problem: string | undefined;
  const waits: number[] = [];
  const reply = async <T>(value: () => T, ms = 0): Promise<Answer<T>> => {
    const answer = state === "fine" ? ok(value()) : state === "down" ? failed : outside;
    await pass(ms);
    return answer;
  };
  const needs: LiveNeeds = {
    api: {
      me: () => reply(() => ({ login: "someone", admin: true, owner: true, known: true })),
      shop: () =>
        reply(() => ({ repo_url: "https://github.com/someone/game", pipelines: [PIPELINE], problem })),
      orders: () => reply(() => [...server.values()], 15),
      order: (number) => {
        asked.push(number);
        return reply(() => server.get(number) ?? order(number));
      },
    },
    listen: (heard) => {
      hearing = heard;
      return {
        close: () => {
          closed += 1;
        },
      };
    },
    after: (ms, work) => {
      waits.push(ms);
      later.push(work);
      return () => {
        later.splice(0, later.length, ...later.filter((one) => one !== work));
      };
    },
  };
  const live = createLive(needs);
  return {
    live,
    server,
    asked,
    waiting: () => later.length,
    waits,
    breakShop: (what: string | undefined) => {
      problem = what;
    },
    hear: () => {
      if (!hearing) throw new Error("还没有开始听");
      return hearing;
    },
    be: (next: typeof state) => {
      state = next;
    },
    wait: async () => {
      for (const work of later.splice(0)) work();
      await settle();
    },
    closed: () => closed,
    inside: (): Inside => {
      const view = live.view();
      if (view.kind !== "inside") throw new Error(`现在是 ${view.kind}`);
      return view;
    },
  };
}

describe("界面跟着工厂走", () => {
  test("先听再取，取的时候发生的变化不会漏", async () => {
    const { live, hear, server, inside } = world([order(1)]);
    const starting = live.start();
    server.set(1, order(1, { title: "改过的" }));
    hear().news(news(1, 1));
    await starting;
    await settle();
    expect(inside().orders.get(1)?.title).toBe("改过的");
  });

  test("重新取全部的时候来了新变化，旧的不会盖掉新的", async () => {
    const { live, hear, server, inside, asked } = world([order(1)]);
    await live.start();
    hear().reset();
    server.set(1, order(1, { title: "改过的" }));
    hear().news(news(2, 1));
    await expect.poll(() => asked).toEqual([1, 1]);
    await settle();
    expect(inside().orders.get(1)?.title).toBe("改过的");
  });

  test("有消息就重新取那一张", async () => {
    const { live, hear, server, inside, asked } = world([order(1), order(2)]);
    await live.start();
    server.set(2, order(2, { title: "新的" }));
    hear().news(news(5, 2));
    await settle();
    expect(asked).toEqual([2]);
    expect(inside().orders.get(2)?.title).toBe("新的");
    expect(inside().heard).toBe(5);
  });

  test("一张订单连着来很多消息，不会每条都去取", async () => {
    const { live, hear, asked } = world([order(1)]);
    await live.start();
    for (let seq = 1; seq <= 20; seq += 1) hear().news(news(seq, 1));
    await settle();
    expect(asked.length).toBeLessThanOrEqual(2);
  });

  test("看不懂的消息不影响别的", async () => {
    const { live, hear, asked, inside } = world([order(1)]);
    await live.start();
    hear().news(JSON.stringify({ seq: 1, order: 1, at_ms: 0, news: { kind: "以后才有的" } }));
    await settle();
    expect(asked).toEqual([]);
    expect(inside().orders.size).toBe(1);
  });

  test("要求重来就全部重新取", async () => {
    const { live, hear, server, inside } = world([order(1)]);
    await live.start();
    server.set(7, order(7));
    hear().reset();
    await settle();
    expect([...inside().orders.keys()]).toEqual([1, 7]);
  });

  test("取一张没取到，过一会儿再取", async () => {
    const { live, hear, server, inside, be, wait } = world([order(1)]);
    await live.start();
    server.set(1, order(1, { title: "改过的" }));
    be("down");
    hear().news(news(2, 1));
    await settle();
    be("fine");
    await wait();
    expect(inside().orders.get(1)?.title).toBe("改过的");
  });

  test("重来多少次，定时去看的都只有一个", async () => {
    const { live, hear, waiting } = world([order(1)]);
    await live.start();
    for (let count = 0; count < 5; count += 1) {
      hear().reset();
      await settle();
    }
    expect(waiting()).toBe(1);
  });

  test("流水线配置有问题时，隔一小会儿就再看一次", async () => {
    const { live, breakShop, wait, waits, inside } = world([order(1)]);
    breakShop("写错了");
    await live.start();
    expect(inside().shop.problem).toBe("写错了");
    breakShop(undefined);
    await wait();
    expect(inside().shop.problem).toBeUndefined();
    const [broken = 0, fine = 0] = waits;
    expect(broken).toBeLessThan(fine);
  });

  test("开始时连不上，过一会儿自己再来", async () => {
    const { live, be, wait, inside } = world([order(1)]);
    be("down");
    await live.start();
    expect(live.view().kind).toBe("loading");
    be("fine");
    await wait();
    expect(inside().orders.size).toBe(1);
  });

  test("没有权限就回到门口，不再听", async () => {
    const { live, be, closed } = world([order(1)]);
    be("out");
    await live.start();
    expect(live.view()).toEqual({ kind: "outside" });
    expect(closed()).toBe(1);
  });

  test("看到一半被收回权限，断开时就能发现", async () => {
    const { live, be, hear } = world([order(1)]);
    await live.start();
    be("out");
    hear().state(false);
    await settle();
    expect(live.view()).toEqual({ kind: "outside" });
  });

  test("只是网断了，东西留着，标出来没有连上", async () => {
    const { live, be, hear, inside } = world([order(1)]);
    await live.start();
    be("down");
    hear().state(false);
    await settle();
    expect(inside()).toMatchObject({ live: false });
    expect(inside().orders.size).toBe(1);
  });
});
