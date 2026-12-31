import { expect, test } from "vitest";
import type { MachineView, Model, PipelineView, SkillText } from "../src/generated/protocol.ts";
import {
  addStep,
  backTargets,
  blank,
  changeStep,
  changedSkills,
  copyOf,
  crew,
  draftOf,
  effortName,
  flaws,
  isChanged,
  modelText,
  moveStep,
  projectText,
  proposalText,
  removeStep,
  sharedBy,
  standing,
  takes,
  type Draft,
} from "../src/model/factory.ts";

const PIPELINE: PipelineView = {
  id: "words",
  name: "写文案",
  when: "",
  max_back: 3,
  steps: [
    { id: "write", name: "写", human: false, team: false, skill: "write", output: ["document"] },
    { id: "pick", name: "你看", human: true, team: false, back: "write" },
    { id: "check", name: "检查", human: false, team: true, skill: "review", back: "write" },
  ],
};
const SKILLS: readonly SkillText[] = [
  { name: "write", text: "写三句" },
  { name: "review", text: "挑毛病" },
];
const machine = (more: Partial<MachineView> = {}): MachineView => ({
  machine: "mac-7",
  online: true,
  tuning: { enabled: true, slots: 3 },
  doing: [],
  projects: [],
  ...more,
});
const model = (more: Partial<Model> = {}): Model => ({
  engine: "codex",
  provider: "coast",
  model: "coast-3",
  effort: "high",
  fast: "off",
  name: "Coast 3",
  source: "Coast",
  ...more,
});
const texts = (draft: Draft): readonly string[] => flaws(draft, SKILLS).map(({ text }) => text);

test("机器的情况一句话说清", () => {
  const hour = 3_600_000;
  expect(standing(machine(), 0)).toBe("在线，接活中");
  expect(standing(machine({ tuning: { enabled: false, slots: 1 } }), 0)).toBe("在线，暂停接活");
  expect(standing(machine({ project: { kind: "preparing" } }), 0)).toBe("在线，正在准备项目");
  const broken = machine({ project: { kind: "broken", reason: "拉不下来" } });
  expect(standing(broken, 0)).toBe("在线，项目没准备好，先不派活");
  expect([projectText(broken), projectText(machine({ project: { kind: "ready" } }))]).toEqual([
    "拉不下来。它会自己再试",
    "准备好了",
  ]);
  expect(projectText({ ...broken, online: false })).toBe("连上以后才知道");
  expect(standing(machine({ online: false }), 0)).toBe("还没连上过");
  expect(standing(machine({ online: false, seen_at_ms: hour }), 3 * hour)).toBe("离线，2 小时前还在");
  const doing = [{ order: 1, title: "灯", step: "做", since_ms: 0 }];
  expect(crew([])).toContain("还没有机器");
  expect(crew([machine(), machine({ online: false })])).toBe("1 台在线，都闲着");
  expect(crew([machine({ doing })])).toBe("1 台在线，正在做 1 张");
  expect(takes({ enabled: true, slots: 1 }, [PIPELINE])).toBe("全部");
  expect(takes({ enabled: true, slots: 1, pipelines: ["words", "old"] }, [PIPELINE])).toBe(
    "写文案、old（已删）",
  );
});

test("选的模型写得让人看懂", () => {
  expect(modelText(null)).toBeUndefined();
  expect(modelText(model())).toBe("Coast 3 · 高");
  expect(modelText(model({ effort: "", fast: "on" }))).toBe("Coast 3 · Fast");
  expect([effortName("xhigh"), effortName("odd"), effortName("low", "省")]).toEqual(["很高", "odd", "省"]);
});

test("没动过就不算改，配置里的写法原样留着", () => {
  const draft = draftOf(PIPELINE);
  expect(isChanged(draft, PIPELINE, SKILLS)).toBe(false);
  expect(flaws(draft, SKILLS)).toEqual([]);
  expect(isChanged(changeStep(draft, 0, { name: "写一写" }), PIPELINE, SKILLS)).toBe(true);
  expect(isChanged(changeStep(draft, 0, { name: "写" }), PIPELINE, SKILLS)).toBe(false);
  expect(isChanged({ ...draft, skills: { write: "写三句" } }, PIPELINE, SKILLS)).toBe(false);
  const rewritten = { ...draft, skills: { write: "写四句", other: "没用上" } };
  expect(isChanged(rewritten, PIPELINE, SKILLS)).toBe(true);
  expect(changedSkills(rewritten, SKILLS)).toEqual([{ name: "write", text: "写四句" }]);
  expect(isChanged(blank(), undefined, SKILLS)).toBe(true);
});

test("删掉别人要退回的那一步，指得出是谁受了影响", () => {
  const draft = removeStep(draftOf(PIPELINE), 0);
  expect(texts(draft)).toEqual([
    "第 1 步不能停下来等你看，这时还没有东西可看",
    "第 1 步「你看」没通过要退回到「写」，可「写」已经删了",
    "第 2 步「检查」没通过要退回到「写」，可「写」已经删了",
  ]);
  const flaw = flaws(draft, SKILLS).at(-1);
  expect(flaw).toMatchObject({ step: 1, field: "back" });
});

test("挪动、改名和换人做，错在哪一步说哪一步", () => {
  const draft = draftOf(PIPELINE);
  const late = moveStep(draft, 0, 2);
  expect(late.pipeline.steps.map(({ id }) => id)).toEqual(["pick", "check", "write"]);
  expect(texts(late)).toContain("第 2 步「检查」没通过要退回到「写」，可「写」排到它后面去了");
  expect(moveStep(draft, 0, 3)).toBe(draft);
  const waiting = changeStep(changeStep(draft, 0, { human: true }), 1, { human: false });
  expect(texts(waiting)).toContain("第 2 步「你看」没通过要退回到「写」，可「写」是停下来等你看的");
  expect(waiting.pipeline.steps[0]).toEqual({ id: "write", name: "写", human: true, team: false });
  expect(texts({ ...draft, pipeline: { ...PIPELINE, name: " " } })).toEqual(["给这条流水线起个名字"]);
  expect(texts(addStep(draft))).toEqual(["第 4 步没写名字"]);
  const named = changeStep(draft, 0, { skill: "Bad Name" });
  expect(texts(named)[0]).toContain("第 1 步「写」的 Skill 名字不对");
  expect(texts({ ...draft, skills: { review: "  " } })).toEqual(["第 3 步「检查」的 Skill 还没写怎么做"]);
});

test("最多二十步，加不上去就不加", () => {
  let draft = blank();
  for (let count = 0; count < 30; count += 1) draft = addStep(draft);
  expect(draft.pipeline.steps).toHaveLength(20);
  expect(new Set(draft.pipeline.steps.map(({ id }) => id)).size).toBe(20);
  expect(draft.pipeline.id).toMatch(/^p-[a-z0-9]{6}$/u);
});

test("复制的是另一条，改它不动原来的", () => {
  const copy = copyOf(PIPELINE);
  expect(copy.pipeline.name).toBe("写文案（副本）");
  expect(copy.pipeline.id).not.toBe(PIPELINE.id);
  expect(copy.pipeline.steps).toEqual(PIPELINE.steps);
});

test("能退回到哪、Skill 还有谁在用", () => {
  expect(backTargets(PIPELINE, 2).map(({ id }) => id)).toEqual(["write"]);
  const other = { ...PIPELINE, id: "other", name: "另一条" };
  expect(sharedBy("review", [PIPELINE, other], draftOf(PIPELINE), "check")).toEqual(["另一条的「检查」"]);
  expect(sharedBy("write", [PIPELINE], draftOf(PIPELINE), "write")).toEqual([]);
  const proposal = { number: 1, url: "", title: "改流水线：写文案", at_ms: 0 };
  expect(proposalText(proposal)).toBe("有一份改动还没生效：改流水线「写文案」");
});
