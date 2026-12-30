import { z } from "zod";
import {
  Check,
  Offer,
  Verdict,
  type FileKind,
  type HandedIn,
  type Input,
  type Ticket,
  type Work,
} from "../generated/protocol.ts";
import type { Delivery, Link } from "../link/link.ts";
import type { Inspected } from "./machine.ts";

const KIND_NAMES: Readonly<Record<FileKind, string>> = {
  image: "图片",
  video: "视频",
  model: "模型",
  document: "文档",
  other: "其他文件",
};

const HandIn = z.object({ run: z.string(), files: z.array(Offer).min(1) });
const About = z.object({ run: z.string() });
const Deliver = z.object({
  run: z.string(),
  verdict: Verdict,
  note: z.string().min(1),
  checks: z.array(Check).optional(),
  pull: z.string().min(1).optional(),
});

export type ToolReply =
  { readonly ok: true; readonly result: unknown } | { readonly ok: false; readonly message: string };

export interface ToolNeeds {
  readonly link: Link;
  readonly session: string | undefined;
  readonly inspect: (run: string, session: string) => Promise<Inspected>;
  readonly settled: (run: string) => void;
  readonly alive: (run: string) => void;
}

const ONLINE =
  "这些命令要联网。报 Could not resolve host 或连不上，多半是你的运行环境默认不让联网：申请联网权限，再跑同一条命令，不要因此说做不了";

const names = (kinds: readonly FileKind[]): string => kinds.map((kind) => KIND_NAMES[kind]).join("、");

const uploading = (run: string): string => `
1. 要交的文件都放进当前目录的 out 文件夹，不放中间文件，文件名看得出是什么。
2. 算出每个文件的字节数和 md5（32 位十六进制）。
3. 调用 A3-118 插件的 hand_in，run 填 ${run}。
4. 照它返回的命令逐个上传，把 FILE 换成文件的路径。
5. 全部传完，调用 hand_in_done，run 填 ${run}。它说齐了才算交完，缺什么就补什么。

文件改过以后，从第 2 步重新来一遍。`;

const delivering = (run: string): string => `
做完以后调用 A3-118 插件的 deliver，run 填 ${run}。**调用成功才算交，光回答不算。**

- verdict：passed 是通过，rejected 是没通过，blocked 是缺东西做不了。
- note：做了什么，或者为什么没通过、缺什么。写给人看，两三句话说清楚。
- checks：查过的每一项和结论，passed、failed 或 untested。没查的写 untested 和原因，不能当成通过。
- pull：任务单里要 PR 说明时才写，写完整的。

它不收就照原因改好再交。前面的节点交过文件时，调用 get_files 看，run 也填 ${run}。
还没做完、在等协同时，不用交。`;

export function briefing({ run, expects, delivers }: Work): string {
  const parts: string[] = [];
  if (expects !== undefined && expects.length > 0)
    parts.push(`这件活必须交：${names(expects)}。每样至少一个，做完后这样交：\n${uploading(run)}`);
  if (delivers) parts.push(`## 怎么交结论\n${delivering(run)}`);
  return parts.map((part) => `\n\n---\n\n${part}`).join("");
}

export function lacking(run: string, reason: string): string {
  return `${reason}。请补上，做法是：\n${uploading(run)}`;
}

export function nudge(run: string): string {
  return `${run} 还没有交结论。做完了就调用 A3-118 插件的 deliver。做不了也要交，verdict 写 blocked，说明缺什么。还在做，或者在等协同，就调用 not_yet，run 填 ${run}。`;
}

function upload({ upload }: Ticket): string {
  if (!upload) return "已经交过，不用再传";
  const headers = upload.headers.map(({ name, value }) => `-H "${name}: ${value}"`).join(" ");
  return `curl -sS -o /dev/null -w "%{http_code}" -T "FILE" ${headers} "${upload.url}"`;
}

function download({ name, bytes, md5, url }: Input): unknown {
  return { name, bytes, md5, download: `curl -sS -o "${name}" "${url}"` };
}

function verdict({ absent, missing }: HandedIn): ToolReply {
  if (absent.length > 0) {
    const reason = "没有传到，或者大小和报的不一样";
    return { ok: false, message: `${absent.join("、")} ${reason}。重新算一遍字节数和 md5，再调用 hand_in` };
  }
  if (missing.length > 0) return { ok: false, message: `还缺：${names(missing)}。做好后调用 hand_in` };
  return { ok: true, result: { done: true, note: "都收到了，也核对过了" } };
}

function received(delivery: Delivery): ToolReply {
  switch (delivery.kind) {
    case "taken":
      return { ok: true, result: { done: true, note: "工厂收到了，这个节点交完了" } };
    case "later":
      return { ok: false, message: "现在连不上工厂，过一会儿用同样的内容再交一次" };
    case "incomplete":
    case "refused":
      return { ok: false, message: delivery.reason };
  }
}

export async function useTool(needs: ToolNeeds, tool: string, args: unknown): Promise<ToolReply> {
  const { link, session, inspect, settled, alive } = needs;
  switch (tool) {
    case "hand_in": {
      const asked = HandIn.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      const answer = await link.offer(asked.data.run, asked.data.files);
      if (!answer.ok) return { ok: false, message: answer.reason };
      const files = answer.value.files.map((ticket) => ({ name: ticket.name, upload: upload(ticket) }));
      const next = "输出 200 是传好了，409 或 412 是以前传过，都算成功。全部传完再调用 hand_in_done";
      const note = ONLINE;
      return { ok: true, result: { files, next, note } };
    }
    case "hand_in_done": {
      const asked = About.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      const answer = await link.check(asked.data.run);
      return answer.ok ? verdict(answer.value) : { ok: false, message: answer.reason };
    }
    case "get_files": {
      const asked = About.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      const answer = await link.inputs(asked.data.run);
      if (!answer.ok) return { ok: false, message: answer.reason };
      const files = answer.value.files.map(download);
      return { ok: true, result: { files, note: files.length > 0 ? ONLINE : "前面没有交过文件" } };
    }
    case "deliver": {
      const asked = Deliver.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      if (session === undefined) return { ok: false, message: "Cindy 没有说是哪个会话在交，需要更新 Cindy" };
      const { run, ...result } = asked.data;
      const inspected = await inspect(run, session);
      if (!inspected.ok) return { ok: false, message: inspected.reason };
      const used = inspected.used === undefined ? {} : { used: inspected.used };
      const delivery = await link.submit(run, { kind: "delivered", session, ...result, ...used });
      if (delivery.kind === "taken") settled(run);
      return received(delivery);
    }
    case "not_yet": {
      const asked = About.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      alive(asked.data.run);
      return { ok: true, result: { note: "好，做完再交" } };
    }
    default:
      return { ok: false, message: `没有 ${tool} 这个工具` };
  }
}
