import { expect, test } from "vitest";
import { CindyError } from "../src/cindy/cindy.ts";
import { plainText, realCindy, type RawCindy } from "../src/cindy/real.ts";

const unused = () => Promise.reject(new Error("这条用例用不到"));

const raw = (tasks: Partial<RawCindy["tasks"]>, fetch: RawCindy["fetch"] = unused): RawCindy => ({
  fetch,
  network: { read: unused, close: () => Promise.resolve({ ok: true }) },
  tasks: {
    create: unused,
    get: unused,
    send: unused,
    getRun: unused,
    cancel: unused,
    readMessages: unused,
    ...tasks,
  },
});

test("找回答时会往后翻页，只认最后那条的编号", async () => {
  const asked: unknown[] = [];
  const cindy = realCindy(
    raw({
      readMessages: (request) => {
        asked.push(request["after"]);
        return Promise.resolve(
          request["after"] === undefined
            ? { items: [{ id: "m1", content: "旧的" }], nextCursor: "p2" }
            : { items: [{ id: "m2", content: [{ type: "text", text: "新的" }] }], nextCursor: null },
        );
      },
    }),
    unused,
  );
  expect(await cindy.readMessage("s1", "m2")).toBe("新的");
  expect(asked).toEqual([undefined, "p2"]);
  await expect(cindy.readMessage("s1", "m3")).rejects.toThrow("找不到");
});

test("让会话停手时带着操作编号", async () => {
  const asked: unknown[] = [];
  const cancel = (request: unknown) => {
    asked.push(request);
    return Promise.resolve({ status: "stopping" });
  };
  await realCindy(raw({ cancel }), unused).cancel("h1", "r1-cancel");
  expect(asked).toEqual([{ runId: "h1", requestKey: "r1-cancel" }]);
});

test("还没有定论的状态不当成做完", async () => {
  const state = (run: unknown) => realCindy(raw({ getRun: () => Promise.resolve(run) }), unused).getRun("h1");
  for (const status of ["queued", "running", "stopping", "reconciling"]) {
    expect(await state({ status })).toEqual({ kind: "working" });
  }
  expect(await state({ status: "completed", outputMessageId: "m1" })).toEqual({
    kind: "answered",
    message: "m1",
  });
  expect((await state({ status: "completed" })).kind).toBe("failed");
  expect((await state({ status: "interrupted" })).kind).toBe("failed");
  await expect(state({ status: "没见过的" })).rejects.toMatchObject({ code: "UNREADABLE" });
});

test("Cindy 的错误带着编号，分得清能不能再试", async () => {
  const failing = (error: unknown) =>
    realCindy(
      raw({
        get: () => {
          throw error;
        },
      }),
      unused,
    ).getSession("s1");
  const known = (code: string, retryable: boolean) => Object.assign(new Error("说明"), { code, retryable });
  await expect(failing(known("TASK_BUSY", false))).rejects.toMatchObject({ retryable: true });
  await expect(failing(known("PERMISSION_DENIED", false))).rejects.toMatchObject({ retryable: false });
  await expect(failing(known("OTHER", true))).rejects.toMatchObject({ retryable: true });
  await expect(failing(new Error("管道断了"))).rejects.toBeInstanceOf(CindyError);
});

test("打开连接：没连上、被拒绝、连上，分得清", async () => {
  const open = (answer: unknown) =>
    realCindy(
      raw({}, () => Promise.resolve(answer)),
      unused,
    ).open("https://a3-118.example.com/v1/work");
  expect(await open({ ok: false, message: "超时" })).toEqual({ kind: "unreachable", reason: "超时" });
  expect(await open({ ok: true, status: 401, connectionId: "c1" })).toEqual({ kind: "refused", status: 401 });
  expect(await open({ ok: true, status: 200, connectionId: "c1" })).toEqual({
    kind: "open",
    connection: "c1",
  });
});

test("回答的几种存法都读得出来，读不懂就说", () => {
  expect(plainText("在")).toBe("在");
  expect(plainText([{ type: "thinking" }, { type: "text", text: "在" }])).toBe("在");
  expect(plainText({ role: "assistant", content: [{ type: "text", text: "在" }] })).toBe("在");
  expect(plainText({ text: "在" })).toBe("在");
  expect(() => plainText({ odd: 1 })).toThrow("读不懂");
});
