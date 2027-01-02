import type {
  AdviceKind,
  AdviceView,
  AttemptView,
  CiState,
  Code,
  CommandKind,
  EventView,
  FileView,
  OrderView,
  PipelineView,
  Prompt,
  PromptKind,
  StepView,
  Wait,
} from "../generated/protocol.ts";

export type Mood = "waiting" | "working" | "asking" | "stopped" | "done" | "gone";
export type Cell = "done" | "now" | "bad" | "rest";

export interface Lane {
  readonly id: string;
  readonly name: string;
  readonly about: string;
  readonly human: boolean;
  readonly orders: readonly OrderView[];
}

export interface Choice {
  readonly id: string;
  readonly name: string;
  readonly when: string;
  readonly route: string;
  readonly waiting: number;
  readonly busy: number;
}

const KINDS: Readonly<Record<string, string>> = {
  image: "图片",
  video: "视频",
  model: "模型",
  document: "文档",
  code: "代码",
  other: "文件",
};
const SHOWN_AFTER_MERGE = 6;
export const QUEUE = "queue";
export const DONE = "done";
const FORMAL = "pr/review";

export function mood({ state, review, merging }: OrderView): Mood {
  switch (state.kind) {
    case "looking":
    case "waiting":
    case "opening":
    case "queued":
      return "waiting";
    case "advised":
      return "asking";
    case "working":
      return state.prompt || state.asked ? "asking" : "working";
    case "recording":
    case "finishing":
    case "cancelling":
      return "working";
    case "asking":
      return "asking";
    case "stopped":
      return "stopped";
    case "ready":
      if (merging) return merging.problem ? "stopped" : "working";
      if (review) return review.needs_help ? "asking" : "working";
      return "done";
    case "merged":
    case "cancelled":
      return "gone";
  }
}

const UNSTARTED: readonly OrderView["state"]["kind"][] = ["looking", "advised", "waiting"];
export const isUnstarted = ({ state }: OrderView): boolean => UNSTARTED.includes(state.kind);

export const isRouteOpen = (order: OrderView): boolean =>
  order.look?.picks === true && !order.look.advice?.pipeline && isUnstarted(order);

const ADVICE: Readonly<Record<AdviceKind, string>> = {
  go: "可以开工",
  belongs: "像是 # 的意见",
  same: "和 # 重复",
  wait: "要等 #",
  clash: "和 # 冲突",
  unclear: "还没说清楚",
  failed: "工头没看成",
};

export const advised = ({ kind, about }: Pick<AdviceView, "kind" | "about">): string =>
  ADVICE[kind].replace("#", `#${about ?? ""}`);

export const needsYou = (order: OrderView): boolean => ["asking", "stopped"].includes(mood(order));

export function clock(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  const [hours, minutes] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60];
  const two = (value: number): string => String(value).padStart(2, "0");
  const rest = two(seconds % 60);
  return hours > 0 ? `${hours}:${two(minutes)}:${rest}` : `${minutes}:${rest}`;
}

export function moment(atMs: number, nowMs: number): string {
  const [at, now] = [new Date(atMs), new Date(nowMs)];
  const time = at.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false });
  if (at.toDateString() === now.toDateString()) return time;
  const yesterday = new Date(nowMs - 86_400_000).toDateString() === at.toDateString();
  return yesterday ? `昨天 ${time}` : `${at.getMonth() + 1}月${at.getDate()}日`;
}

export function ago(atMs: number, nowMs: number): string {
  const minutes = Math.floor(Math.max(0, nowMs - atMs) / 60_000);
  if (minutes < 1) return "刚刚";
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours} 小时前` : `${Math.floor(hours / 24)} 天前`;
}

export function saysItself(order: OrderView): boolean {
  const { state } = order;
  if (isUnstarted(order) || ["asking", "stopped", "ready"].includes(state.kind)) return true;
  return state.kind === "working" && Boolean(state.prompt ?? state.asked);
}

const WAITS: Readonly<Record<Wait, string>> = {
  no_machine: "还没有机器",
  needs_permission: "请工厂主人为接单机器允许完全访问",
  needs_plugin: "选择会话权限需要 0.14.0 或更新的插件",
  not_taken: "没有机器接这条流水线",
  paused: "机器暂停接活了",
  away: "等机器上线",
  unready: "机器还在准备项目",
  renewing: "机器在更新插件",
  busy: "等机器空出来",
};

const PROMPTS: Readonly<Record<PromptKind, string>> = {
  approval: "等你批准",
  question: "等你回答",
  plan: "等你看计划",
  other: "等你点一下",
};

export function doorway({ session, app }: Prompt, phone: boolean): string {
  return `${phone ? app : "cindy"}://session/${encodeURIComponent(session)}`;
}

export function status(order: OrderView, nowMs: number): string {
  const { state, paused } = order;
  if (paused && state.kind === "queued") return "暂停了";
  const held = paused ? "，做完就停" : "";
  switch (state.kind) {
    case "looking":
      if (typeof state.since_ms === "number") return `工头在看 ${clock(nowMs - state.since_ms)}`;
      return state.wait === "away" ? "等工头上线" : "等工头来看";
    case "advised":
      return order.look?.advice ? advised(order.look.advice) : "等你定";
    case "waiting":
      return `等 #${state.on} 合并`;
    case "opening":
      return "正在开工";
    case "queued":
      return state.wait ? WAITS[state.wait] : "马上开始";
    case "working":
      if (state.asked) return PROMPTS.question;
      if (state.prompt) return PROMPTS[state.prompt.what];
      return `在做 ${clock(nowMs - state.since_ms)}${held}`;
    case "recording":
      return `正在记结果${held}`;
    case "finishing":
      return "PR 正在转正";
    case "asking":
      return "等你看";
    case "stopped":
      return "停下了，等你处理";
    case "ready":
      if (order.merging) return order.merging.problem ? "没合上，等你处理" : "正在合并";
      return order.review?.status ?? "做完了，等你合并";
    case "cancelling":
      return "正在撤销";
    case "merged":
      return "已合并";
    case "cancelled":
      return "已撤销";
  }
}

export function answerOf(picked: string | undefined, words: string): string {
  const own = words.trim();
  return picked === undefined || own === "" ? (picked ?? own) : `${picked}。${own}`;
}

export const amount = ({ commits, files, added, removed }: Code): string =>
  `${commits} 个提交，${files} 个文件，加 ${added} 行，减 ${removed} 行`;

export function about({ human, team, output }: StepView): string {
  if (human) return "停下来等你";
  const kinds = (output ?? []).map((kind) => KINDS[kind] ?? kind);
  return [team ? "协同会话" : "主会话", ...(kinds.length > 0 ? [`交${kinds.join("、")}`] : [])].join(" · ");
}

export function lastOf(order: OrderView, step: string): AttemptView | undefined {
  return order.attempts.findLast((attempt) => attempt.step === step);
}

export function cells(order: OrderView): readonly Cell[] {
  const { steps } = order.pipeline;
  const feeling = mood(order);
  if (order.state.kind === "ready" || order.state.kind === "merged") return steps.map(() => "done");
  const at = steps.findIndex((step) => step.id === order.step);
  if (isUnstarted(order)) return steps.map(() => "rest");
  return steps.map((_, index) => {
    if (index < at) return "done";
    if (index > at || feeling === "gone") return "rest";
    if (feeling === "stopped") return "bad";
    return feeling === "waiting" && order.attempts.length === 0 ? "rest" : "now";
  });
}

export function lanes(pipeline: PipelineView, orders: readonly OrderView[]): readonly Lane[] {
  const ours = orders.filter((order) => order.pipeline.id === pipeline.id);
  const known = new Set(pipeline.steps.map((step) => step.id));
  const place = (order: OrderView): string => {
    const feeling = mood(order);
    if (order.state.kind === "ready" && order.review) return FORMAL;
    if (feeling === "gone" || ["ready", "finishing"].includes(order.state.kind)) return DONE;
    if (isUnstarted(order) || (feeling === "waiting" && order.attempts.length === 0)) return QUEUE;
    return order.step !== undefined && order.step !== null && known.has(order.step) ? order.step : QUEUE;
  };
  const placed = Map.groupBy(ours, place);
  const inOrder = (id: string): readonly OrderView[] =>
    (placed.get(id) ?? []).toSorted(
      (one, other) => Number(needsYou(other)) - Number(needsYou(one)) || one.number - other.number,
    );
  const formal = inOrder(FORMAL);
  const finished = (placed.get(DONE) ?? []).toSorted(
    (one, other) => Number(needsYou(other)) - Number(needsYou(one)) || other.number - one.number,
  );
  const open = finished.filter((order) => mood(order) !== "gone");
  const merged = finished.filter((order) => order.state.kind === "merged").slice(0, SHOWN_AFTER_MERGE);
  return [
    { id: QUEUE, name: "排队", about: "等着开工", human: false, orders: inOrder(QUEUE) },
    ...pipeline.steps.map((step) => ({
      id: step.id,
      name: step.name,
      about: about(step),
      human: step.human,
      orders: inOrder(step.id),
    })),
    ...(formal.length
      ? [{ id: FORMAL, name: "正式评审", about: "看报告和合并条件", human: false, orders: formal }]
      : []),
    { id: DONE, name: "做完", about: "等你合并", human: false, orders: [...open, ...merged] },
  ];
}

export function pipelines(
  known: readonly PipelineView[],
  orders: readonly OrderView[],
): readonly PipelineView[] {
  const all = new Map(known.map((pipeline) => [pipeline.id, pipeline]));
  for (const order of orders)
    if (mood(order) !== "gone" && !all.has(order.pipeline.id)) all.set(order.pipeline.id, order.pipeline);
  return [...all.values()];
}

export interface Repo {
  readonly owner: string;
  readonly name: string;
}

export function repo(url: string): Repo | undefined {
  const [name, owner] = url.replace(/\/+$/u, "").split("/").toReversed();
  return name && owner ? { owner, name } : undefined;
}

export function choices(all: readonly PipelineView[], orders: readonly OrderView[]): readonly Choice[] {
  return all.map(({ id, name, when, steps }) => {
    const ours = orders.filter((order) => order.pipeline.id === id);
    const busy = ours.filter((order) => ["waiting", "working"].includes(mood(order)));
    const route = steps.map((step) => step.name).join(" → ");
    return { id, name, when, route, waiting: ours.filter(needsYou).length, busy: busy.length };
  });
}

export const fileUrl = (run: string, file: FileView): string => `/v1/runs/${run}/files/${file.number}/open`;

export function cover(order: OrderView): string | undefined {
  for (const { run, files } of order.attempts.toReversed()) {
    const image = files?.find((file) => file.kind === "image");
    if (image) return fileUrl(run, image);
  }
  return undefined;
}

export type Light = CiState | "unknown";

export const LIGHTS: Readonly<Record<Light, string>> = {
  failed: "没过",
  running: "在跑",
  passed: "通过",
  skipped: "跳过",
  unknown: "看不全",
};

export function light({ ci }: OrderView): Light | undefined {
  if (!ci) return undefined;
  const worst = ci.runs[0]?.state;
  return ci.problem && worst !== "failed" ? "unknown" : worst;
}

export function gist(order: OrderView): string | undefined {
  if (order.merging?.problem) return order.merging.problem;
  if (order.state.kind === "stopped") return order.state.reason;
  if (isUnstarted(order)) return order.look?.advice?.reason;
  if (order.state.kind === "working" && order.state.asked) return order.state.asked.question;
  return order.attempts.findLast((attempt) => attempt.note !== "")?.note;
}

export const returns = (order: OrderView): number =>
  order.attempts.filter((attempt) => attempt.verdict === "rejected").length;

export function verdict({ verdict, by }: AttemptView): string {
  switch (verdict) {
    case "passed":
      return by === undefined || by === null ? "通过" : "满意";
    case "rejected":
      return "没通过";
    case "blocked":
      return "做不了";
  }
}

export function size(bytes: number): string {
  const units: readonly (readonly [number, string])[] = [
    [1024 ** 3, "GB"],
    [1024 ** 2, "MB"],
    [1024, "KB"],
  ];
  const [unit, name] = units.find(([least]) => bytes >= least) ?? [1, "字节"];
  return `${unit === 1 ? bytes : (bytes / unit).toFixed(1)} ${name}`;
}

export const worthTelling = (events: readonly EventView[]): readonly EventView[] =>
  events.toReversed().filter(({ news }, index, all) => {
    const next = all[index - 1]?.news;
    const told = next?.kind === "stopped" && news.kind === "delivered" && news.note !== "";
    return (news.kind !== "queued" || index === 0) && !(told && next.reason.includes(news.note));
  });

const DEEDS: Readonly<Record<CommandKind, string>> = {
  approve: "满意，往下走",
  back: "退回到",
  retry: "点了重试",
  answer: "答了",
  pause: "暂停了它",
  resume: "让它继续",
  cancel: "撤销了它",
  merge: "点了合并",
  say: "又说",
  start: "让它直接开工",
  hand: "转给了",
};

export function tell({ news }: EventView, { pipeline }: OrderView): string {
  const step = (id: string): string => `「${pipeline.steps.find((step) => step.id === id)?.name ?? id}」`;
  const said = (note: string): string => (note === "" ? "" : `：${note}`);
  switch (news.kind) {
    case "placed":
      return `${news.by} 下了单`;
    case "pull_opened":
      return `开了草稿 PR #${news.pull}`;
    case "queued":
      return `轮到${step(news.step)}了`;
    case "started":
      return `开始做${step(news.step)}，第 ${news.number} 次`;
    case "delivered": {
      const files = news.files > 0 ? `，交了 ${news.files} 个文件` : "";
      const how = { passed: "通过", rejected: "没通过", blocked: "做不了" }[news.verdict];
      return `${step(news.step)}${how}${files}${said(news.note)}`;
    }
    case "returned":
      return `退回到${step(news.to)}`;
    case "asking":
      return `停在${step(news.step)}，等你看`;
    case "prompted":
      return `${step(news.step)}的会话停下来，${PROMPTS[news.what]}`;
    case "questioned":
      return `${step(news.step)}的会话想问：${news.question}`;
    case "pushed":
      return `${step(news.step)}推了代码，${news.commits} 个提交，${news.files} 个文件`;
    case "answered":
      return `有人处理了，${step(news.step)}接着做`;
    case "stopped":
      return `停下来了。${news.reason}`;
    case "commanded": {
      if (news.command === "hand") return `${news.by} 转给了 ${news.note}`;
      const to = news.command === "back" && typeof news.step === "string" ? step(news.step) : "";
      return `${news.by} ${DEEDS[news.command]}${to}${said(news.note)}`;
    }
    case "review":
      return news.status;
    case "looked":
      return `工头：${advised({ kind: news.advice, about: news.about ?? null })}。${news.reason}`;
    case "released":
      return `#${news.on} 合并了，开工`;
    case "finished":
      return "全部做完，PR 转正了";
    case "unmerged":
      return `没合上。${news.reason}`;
    case "merged":
      return "合并了";
    case "cancelled":
      return "撤销了";
  }
}
