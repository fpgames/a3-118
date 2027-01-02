import { describe, expect, test } from "vitest";
import type { CiState, EventView, OrderView } from "../src/generated/protocol.ts";
import {
  DONE,
  QUEUE,
  about,
  ago,
  amount,
  answerOf,
  cells,
  choices,
  clock,
  cover,
  doorway,
  gist,
  lanes,
  light,
  mood,
  needsYou,
  pipelines,
  repo,
  size,
  saysItself,
  status,
  tell,
  worthTelling,
} from "../src/model/order.ts";
import { PIPELINE, attempt, order } from "./orders.ts";

const working = { kind: "working", run: "run-1", machine: "mac-7", since_ms: 0 } as const;
const card = { what: "approval", session: "s 1", app: "cindycn" } as const;
const held = { ...working, prompt: card } as const;
const stopped = { kind: "stopped", reason: "缺一把钥匙" } as const;

function where(one: OrderView): readonly string[] {
  return lanes(PIPELINE, [one])
    .filter((lane) => lane.orders.length > 0)
    .map((lane) => lane.id);
}

describe("卡片放在哪条泳道", () => {
  test("正式评审独立展示，待核实的先让人看，未启用的仍等手动合并", () => {
    const state = { kind: "ready" } as const;
    const review = {
      status: "评审通过，等待合并条件",
      ci: "运行中",
      next: "等 CI",
      needs_help: false,
      auto_merge: true,
    };
    const waiting = order(1, { state, review });
    const verify = order(2, { state, review: { ...review, status: "待核实", needs_help: true } });
    const manual = order(3, { state });
    const all = lanes(PIPELINE, [waiting, manual, verify]);
    expect(all.at(-2)?.orders).toEqual([verify, waiting]);
    expect(all.at(-1)?.orders).toEqual([manual]);
    expect(status(verify, 0)).toBe("待核实");
    expect(needsYou(verify)).toBe(true);
    expect(needsYou(waiting)).toBe(false);
  });
  const passed = [attempt("sketch", 1)];
  test.each<[string, Partial<OrderView>, string[]]>([
    ["正在开工", { state: { kind: "opening" } }, [QUEUE]],
    ["第一个节点还没开始", {}, [QUEUE]],
    ["第一个节点在做", { state: working }, ["sketch"]],
    ["做过一个节点，等下一个", { step: "check", attempts: passed }, ["check"]],
    ["等人看", { step: "pick", state: { kind: "asking" }, attempts: passed }, ["pick"]],
    ["停下了", { step: "check", state: stopped, attempts: passed }, ["check"]],
    ["做完了", { step: "check", state: { kind: "ready" }, attempts: passed }, [DONE]],
    ["正在转正", { step: "check", state: { kind: "finishing" }, attempts: passed }, [DONE]],
    ["合并了", { state: { kind: "merged" }, attempts: passed }, [DONE]],
    ["撤销了", { state: { kind: "cancelled" } }, []],
    ["节点已经从配置里删掉", { step: "gone", state: working, attempts: passed }, [QUEUE]],
  ])("%s", (_, more, expected) => {
    expect(where(order(1, more))).toEqual(expected);
  });

  test("要人处理的排在最前面，其他按下单先后", () => {
    const [queue, sketch] = lanes(PIPELINE, [
      order(3, { state: working }),
      order(2, { state: working }),
      order(9, { state: stopped }),
      order(4, { state: held }),
    ]);
    expect(queue?.orders).toEqual([]);
    expect(sketch?.orders.map(({ number }) => number)).toEqual([4, 9, 2, 3]);
  });

  test("做完的没合并的都留着，合并了的只留最近几张", () => {
    const ready = order(1, { state: { kind: "ready" } });
    const merged = Array.from({ length: 9 }, (_, index) => order(index + 2, { state: { kind: "merged" } }));
    const done = lanes(PIPELINE, [ready, ...merged]).at(-1);
    expect(done?.orders.map(({ number }) => number)).toEqual([1, 10, 9, 8, 7, 6, 5]);
  });
});

describe("工作仓库", () => {
  test.each([
    ["https://github.com/someone/game", { owner: "someone", name: "game" }],
    ["https://git.example.com/team/web/", { owner: "team", name: "web" }],
    ["", undefined],
  ])("%s", (url, expected) => {
    expect(repo(url)).toEqual(expected);
  });
});

describe("流水线标签", () => {
  const old = { ...PIPELINE, id: "old", name: "旧的" };
  test("配置里删掉的流水线，还有没做完的订单就留着", () => {
    const open = order(1, { pipeline: old });
    expect(pipelines([PIPELINE], [open]).map(({ id }) => id)).toEqual(["poster", "old"]);
    expect(pipelines([PIPELINE], [{ ...open, state: { kind: "merged" } }])).toEqual([PIPELINE]);
  });

  test("要人处理的和正在做的分开数，写明每一步", () => {
    const all = [
      order(1, { state: stopped }),
      order(2, { state: { kind: "asking" } }),
      order(3),
      order(4, { state: working }),
      order(5, { state: { kind: "ready" } }),
      order(6, { state: { kind: "merged" } }),
    ];
    const route = "草图 → 挑一张 → 检查";
    expect(choices([PIPELINE, old], all)).toEqual([
      { id: "poster", name: "出图", when: "", route, waiting: 2, busy: 2 },
      { id: "old", name: "旧的", when: "", route, waiting: 0, busy: 0 },
    ]);
  });
});

describe("卡片上的格子", () => {
  const passed = [attempt("sketch", 1)];
  test.each<[string, Partial<OrderView>, string[]]>([
    ["还没开始", {}, ["rest", "rest", "rest"]],
    ["在做第一个", { state: working }, ["now", "rest", "rest"]],
    ["停在第二个", { step: "pick", state: stopped, attempts: passed }, ["done", "bad", "rest"]],
    ["退回第一个，等机器", { attempts: passed }, ["now", "rest", "rest"]],
    ["全部做完", { state: { kind: "ready" } }, ["done", "done", "done"]],
    ["做到一半撤销", { step: "pick", state: { kind: "cancelled" } }, ["done", "rest", "rest"]],
  ])("%s", (_, more, expected) => {
    expect(cells(order(1, more))).toEqual(expected);
  });
});

describe("卡片上的字", () => {
  test("在做的显示做了多久", () => {
    expect(status(order(1, { state: working }), 65_000)).toBe("在做 1:05");
    expect(status(order(1, { state: working, paused: true }), 65_000)).toBe("在做 1:05，做完就停");
    expect(status(order(1, { paused: true }), 0)).toBe("暂停了");
    expect(clock(3_725_000)).toBe("1:02:05");
    expect(clock(-5)).toBe("0:00");
  });

  test.each([
    [59_000, "刚刚"],
    [60_000, "1 分钟前"],
    [3_599_000, "59 分钟前"],
    [3_600_000, "1 小时前"],
    [86_399_000, "23 小时前"],
    [259_200_000, "3 天前"],
    [-5_000, "刚刚"],
  ])("过了 %i 毫秒写成 %s", (passed, expected) => {
    expect(ago(1_000_000_000, 1_000_000_000 + passed)).toBe(expected);
  });

  test("停下了就说原因，没停就说最近一次交了什么", () => {
    const attempts = [attempt("sketch", 1), attempt("pick", 1, { note: "" })];
    expect(gist(order(1, { state: stopped, attempts }))).toBe("缺一把钥匙");
    expect(gist(order(1, { attempts }))).toBe("好了");
    expect(gist(order(1))).toBeUndefined();
  });

  test("交的代码写成一句话", () => {
    const code = { commit: "a1", commits: 2, files: 3, added: 40, removed: 5 };
    expect(amount(code)).toBe("2 个提交，3 个文件，加 40 行，减 5 行");
    expect(about({ id: "do", name: "写", human: false, team: false, output: ["code", "image"] })).toBe(
      "主会话 · 交代码、图片",
    );
  });

  test("只有真的交过图片才有图，用最近的那张", () => {
    const file = { number: 2, name: "a.png", kind: "image", bytes: 1, md5: "", stored: true } as const;
    const text = { ...file, number: 1, name: "a.md", kind: "document" } as const;
    expect(cover(order(1, { attempts: [attempt("sketch", 1, { files: [text] })] }))).toBeUndefined();
    const attempts = [
      attempt("sketch", 1, { files: [file] }),
      attempt("sketch", 2, { files: [text, file] }),
      attempt("check", 1),
    ];
    expect(cover(order(1, { attempts }))).toBe("/v1/runs/run-sketch-2/files/2/open");
  });

  test.each([
    [12, "12 字节"],
    [2_048, "2.0 KB"],
    [5_242_880, "5.0 MB"],
    [2_147_483_648, "2.0 GB"],
  ])("%i 字节写成 %s", (bytes, expected) => {
    expect(size(bytes)).toBe(expected);
  });
});

describe("会话弹出卡片", () => {
  const one = order(1, { step: "sketch", state: held });

  test("和别的要人判断的事一样，算等你", () => {
    expect(mood(one)).toBe("asking");
    expect(needsYou(one)).toBe(true);
    expect(where(one)).toEqual(["sketch"]);
    expect(status(one, 60_000)).toBe("等你批准");
    expect(status(order(1, { state: working }), 60_000)).toBe("在做 1:00");
  });

  test("手机上打开手机的 App，电脑上打开电脑的", () => {
    expect(doorway(card, true)).toBe("cindycn://session/s%201");
    expect(doorway(card, false)).toBe("cindy://session/s%201");
  });
});

describe("会话有事要问", () => {
  const asked = { number: 1, question: "暖光还是冷光", since_ms: 0 };
  const one = order(1, { step: "sketch", state: { ...working, asked } });

  test("算等你，卡片上直接写着问什么", () => {
    expect(mood(one)).toBe("asking");
    expect(where(one)).toEqual(["sketch"]);
    expect(status(one, 60_000)).toBe("等你回答");
    expect(gist(one)).toBe("暖光还是冷光");
  });

  test("选的和写的合成一句话", () => {
    expect([answerOf("暖光", " "), answerOf(undefined, " 都行 "), answerOf("暖光", "别太亮")]).toEqual([
      "暖光",
      "都行",
      "暖光。别太亮",
    ]);
    expect(answerOf(undefined, "")).toBe("");
  });
});

describe("动态", () => {
  const event = (seq: number, news: EventView["news"]): EventView => ({ seq, order: 1, at_ms: 0, news });

  test("说人话，用节点的名字", () => {
    const said = (news: EventView["news"]): string => tell(event(1, news), order(1));
    expect(said({ kind: "returned", from: "check", to: "sketch" })).toBe("退回到「草图」");
    expect(said({ kind: "asking", step: "pick" })).toBe("停在「挑一张」，等你看");
    expect(said({ kind: "prompted", step: "pick", what: "question" })).toBe(
      "「挑一张」的会话停下来，等你回答",
    );
    expect(said({ kind: "pushed", step: "pick", commits: 2, files: 3 })).toBe(
      "「挑一张」推了代码，2 个提交，3 个文件",
    );
    expect(said({ kind: "questioned", step: "pick", question: "多高" })).toBe("「挑一张」的会话想问：多高");
    expect(said({ kind: "commanded", by: "someone", command: "answer", step: "pick", note: "一米" })).toBe(
      "someone 答了：一米",
    );
    expect(said({ kind: "answered", step: "pick" })).toBe("有人处理了，「挑一张」接着做");
    expect(
      said({ kind: "delivered", step: "check", number: 1, verdict: "rejected", note: "太暗", files: 2 }),
    ).toBe("「检查」没通过，交了 2 个文件：太暗");
    expect(said({ kind: "commanded", by: "someone", command: "back", step: "sketch", note: "重画" })).toBe(
      "someone 退回到「草图」：重画",
    );
  });

  test("新的在上面，已经开始做的不再说轮到它", () => {
    const events = [
      event(1, { kind: "queued", step: "sketch" }),
      event(2, { kind: "started", step: "sketch", number: 1 }),
      event(3, { kind: "queued", step: "check" }),
    ];
    expect(worthTelling(events).map(({ seq }) => seq)).toEqual([3, 2]);
  });

  test("做不了就停下来，原因只说一遍", () => {
    const blocked = { kind: "delivered", step: "sketch", number: 1, verdict: "blocked", files: 0 } as const;
    const events = [
      event(1, { ...blocked, note: "缺钥匙" }),
      event(2, { kind: "stopped", reason: "「草图」做不了。缺钥匙" }),
      event(3, { ...blocked, number: 2, note: "还是缺" }),
    ];
    expect(worthTelling(events).map(({ seq }) => seq)).toEqual([3, 2]);
  });
});

test("点了合并，看得出正在合、没合上和合好了，一直留在做完那一列", () => {
  const ready = { step: "check", state: { kind: "ready" } } as const;
  const cases = [
    [{ ...ready }, "做完了，等你合并", "done", false],
    [{ ...ready, merging: { by: "boss" } }, "正在合并", "working", false],
    [{ ...ready, merging: { by: "boss", problem: "检查没过" } }, "没合上，等你处理", "stopped", true],
    [{ state: { kind: "merged" }, merging: { by: "boss" } }, "已合并", "gone", false],
  ] as const;
  for (const [part, said, feeling, calls] of cases) {
    const one = order(1, part);
    expect([status(one, 0), mood(one), needsYou(one)]).toEqual([said, feeling, calls]);
    expect(lanes(PIPELINE, [one]).at(-1)?.orders).toEqual([one]);
  }
  const stuck = order(1, { ...ready, merging: { by: "boss", problem: "检查没过" } });
  expect(gist(stuck)).toBe("检查没过");
  const done = lanes(PIPELINE, [stuck, order(2, ready), order(3, ready)]).at(-1)?.orders;
  expect(done?.map(({ number }) => number)).toEqual([1, 3, 2]);
  const news = (kind: EventView["news"]): string =>
    tell({ seq: 1, order: 1, at_ms: 0, news: kind }, order(1, ready));
  expect(news({ kind: "commanded", by: "boss", command: "merge", note: "" })).toBe("boss 点了合并");
  expect(news({ kind: "unmerged", reason: "检查没过" })).toBe("没合上。检查没过");
  expect(news({ kind: "commanded", by: "boss", command: "say", note: "要蓝的" })).toBe("boss 又说：要蓝的");
});

test("工头看着的、拦下的、排着队的都在排队那一栏，拦下的算等你处理", () => {
  const advice = (kind: "clash" | "wait" | "unclear", about?: number) => ({
    picks: false,
    advice: { kind, ours: true, reason: "都改刷新率", ...(about === undefined ? {} : { about }) },
  });
  const cases = [
    [{ state: { kind: "looking", wait: "away" } }, "等工头上线", "waiting", false, undefined],
    [{ state: { kind: "looking", since_ms: 0 } }, "工头在看 0:12", "waiting", false, undefined],
    [{ state: { kind: "advised" }, look: advice("clash", 7) }, "和 #7 冲突", "asking", true, "都改刷新率"],
    [{ state: { kind: "advised" }, look: advice("unclear") }, "还没说清楚", "asking", true, "都改刷新率"],
    [
      { state: { kind: "waiting", on: 7 }, look: advice("wait", 7) },
      "等 #7 合并",
      "waiting",
      false,
      "都改刷新率",
    ],
  ] as const;
  for (const [part, said, feeling, calls, why] of cases) {
    const one = order(1, { ...part, step: "do" });
    expect([status(one, 12_000), mood(one), needsYou(one), gist(one)]).toEqual([said, feeling, calls, why]);
    expect(lanes(PIPELINE, [one])[0]?.orders).toEqual([one]);
    expect(new Set(cells(one))).toEqual(new Set(["rest"]));
  }
  const open = order(1, { state: { kind: "looking" }, look: { picks: true } });
  const news = (kind: EventView["news"]): string => tell({ seq: 1, order: 1, at_ms: 0, news: kind }, open);
  expect(news({ kind: "looked", advice: "same", about: 7, reason: "一样" })).toBe("工头：和 #7 重复。一样");
  expect(news({ kind: "released", on: 7 })).toBe("#7 合并了，开工");
  expect(news({ kind: "commanded", by: "boss", command: "hand", note: "#7" })).toBe("boss 转给了 #7");
});

test("自动检查只亮最要紧的那一个", () => {
  const run = (state: CiState) => ({ name: state, state });
  const lit = (ci: OrderView["ci"]) => light(order(1, { ci }));
  expect(lit(undefined)).toBeUndefined();
  expect(lit({ runs: [run("failed"), run("running"), run("passed")] })).toBe("failed");
  expect(lit({ runs: [run("passed"), run("skipped")] })).toBe("passed");
  expect(lit({ runs: [], problem: "没有权限" })).toBe("unknown");
  expect(lit({ runs: [run("passed")], problem: "没列全" })).toBe("unknown");
  expect(lit({ runs: [run("failed")], problem: "没列全" })).toBe("failed");
});

test("横幅里说过状态的，标题旁边不再说一遍", () => {
  const state = (one: OrderView["state"]) => saysItself(order(1, { state: one }));
  expect(state({ kind: "asking" })).toBe(true);
  expect(state({ kind: "stopped", reason: "缺钥匙" })).toBe(true);
  expect(state({ kind: "working", run: "r", machine: "mac-7", since_ms: 0 })).toBe(false);
  expect(state({ kind: "merged" })).toBe(false);
});
