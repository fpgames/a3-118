import { expect, test } from "vitest";
import type { HandedIn, Offer, Tickets } from "../src/generated/protocol.ts";
import type { Answer, Link } from "../src/link/link.ts";
import { briefing, useTool } from "../src/roles/hand-in.ts";

const FILE: Offer = { name: "灯.glb", bytes: 3, md5: "0".repeat(32) };
const UPLOAD = {
  url: "https://files.example.com/a?x=1&y=2",
  headers: [{ name: "Content-Type", value: "model/gltf-binary" }],
};

function linkWith(offered: Answer<Tickets>, checked: Answer<HandedIn>): Link {
  const unused = () => Promise.reject(new Error("这里用不到"));
  return {
    state: () => ({ kind: "unset" }),
    answerLimitBytes: () => 0,
    next: unused,
    submit: unused,
    offer: () => Promise.resolve(offered),
    check: () => Promise.resolve(checked),
  };
}

const down = { ok: false, reason: "连不上" } as const;

test("不用交文件的活，什么都不多说", () => {
  expect(briefing({ run: "r1", text: "你好" })).toBe("");
  expect(briefing({ run: "r1", text: "你好", expects: [] })).toBe("");
});

test("报上文件，拿到能直接用的上传命令", async () => {
  const files = [
    { number: 1, name: "灯.glb", upload: UPLOAD },
    { number: 2, name: "图.png" },
  ];
  const link = linkWith({ ok: true, value: { files } }, down);
  expect(await useTool(link, "hand_in", { run: "r1", files: [FILE] })).toMatchObject({
    ok: true,
    result: {
      files: [
        {
          name: "灯.glb",
          upload: `curl -sS -o /dev/null -w "%{http_code}" -T "FILE" -H "Content-Type: model/gltf-binary" "${UPLOAD.url}"`,
        },
        { name: "图.png", upload: "已经交过，不用再传" },
      ],
    },
  });
});

test("核对后说清楚还差什么", async () => {
  const cases = [
    [{ absent: ["灯.glb"], missing: ["model"] }, false, "灯.glb 没有传到"],
    [{ absent: [], missing: ["video", "document"] }, false, "还缺：视频、文档"],
    [{ absent: [], missing: [] }, true, "都收到了"],
  ] as const;
  for (const [{ absent, missing }, ok, text] of cases) {
    const value = { absent: [...absent], missing: [...missing] };
    const reply = await useTool(linkWith(down, { ok: true, value }), "hand_in_done", { run: "r1" });
    expect(reply.ok).toBe(ok);
    expect(JSON.stringify(reply)).toContain(text);
  }
});

test("参数不对、连不上、没有这个工具，都说明原因", async () => {
  const link = linkWith(down, down);
  expect(await useTool(link, "hand_in", { run: "r1", files: [] })).toMatchObject({ ok: false });
  expect(await useTool(link, "hand_in_done", {})).toMatchObject({ ok: false });
  expect(await useTool(link, "hand_in", { run: "r1", files: [FILE] })).toEqual({
    ok: false,
    message: "连不上",
  });
  expect(await useTool(link, "hand_in_done", { run: "r1" })).toEqual({ ok: false, message: "连不上" });
  expect(await useTool(link, "other", {})).toMatchObject({ ok: false });
});
