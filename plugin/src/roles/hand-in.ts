import { z } from "zod";
import { Offer, type FileKind, type HandedIn, type Ticket, type Work } from "../generated/protocol.ts";
import type { Lack, Link } from "../link/link.ts";

const KIND_NAMES: Readonly<Record<FileKind, string>> = {
  image: "图片",
  video: "视频",
  model: "模型",
  document: "文档",
  other: "其他文件",
};

const HandIn = z.object({ run: z.string(), files: z.array(Offer).min(1) });
const Done = z.object({ run: z.string() });

export type ToolReply =
  { readonly ok: true; readonly result: unknown } | { readonly ok: false; readonly message: string };

const names = (kinds: readonly FileKind[]): string => kinds.map((kind) => KIND_NAMES[kind]).join("、");

const howTo = (run: string): string => `
1. 要交的文件都放进当前目录的 out 文件夹，不放中间文件，文件名看得出是什么。
2. 算出每个文件的字节数和 md5（32 位十六进制）。
3. 调用 A3-118 插件的 hand_in，run 填 ${run}。
4. 照它返回的命令逐个上传，把 FILE 换成文件的路径。
5. 全部传完，调用 hand_in_done，run 填 ${run}。它说齐了才算交完，缺什么就补什么。

文件改过以后，从第 2 步重新来一遍。`;

export function briefing({ run, expects }: Work): string {
  if (expects === undefined || expects.length === 0) return "";
  return `\n\n---\n\n这件活必须交：${names(expects)}。每样至少一个，做完后这样交：\n${howTo(run)}`;
}

export function reminder(run: string, { what, reason }: Lack): string {
  switch (what) {
    case "files":
      return `${reason}。请补上，做法是：\n${howTo(run)}`;
    case "words":
      return `${reason}。改好以后，把最后一条回复完整地再写一遍。`;
  }
}

function command({ upload }: Ticket): string {
  if (!upload) return "已经交过，不用再传";
  const headers = upload.headers.map(({ name, value }) => `-H "${name}: ${value}"`).join(" ");
  return `curl -sS -o /dev/null -w "%{http_code}" -T "FILE" ${headers} "${upload.url}"`;
}

function verdict({ absent, missing }: HandedIn): ToolReply {
  if (absent.length > 0) {
    const reason = "没有传到，或者大小和报的不一样";
    return { ok: false, message: `${absent.join("、")} ${reason}。重新算一遍字节数和 md5，再调用 hand_in` };
  }
  if (missing.length > 0) return { ok: false, message: `还缺：${names(missing)}。做好后调用 hand_in` };
  return { ok: true, result: { done: true, note: "都收到了，也核对过了" } };
}

export async function useTool(link: Link, tool: string, args: unknown): Promise<ToolReply> {
  switch (tool) {
    case "hand_in": {
      const asked = HandIn.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      const answer = await link.offer(asked.data.run, asked.data.files);
      if (!answer.ok) return { ok: false, message: answer.reason };
      const files = answer.value.files.map((ticket) => ({ name: ticket.name, upload: command(ticket) }));
      const next = "输出 200 是传好了，409 或 412 是以前传过，都算成功。全部传完再调用 hand_in_done";
      return { ok: true, result: { files, next } };
    }
    case "hand_in_done": {
      const asked = Done.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      const answer = await link.check(asked.data.run);
      return answer.ok ? verdict(answer.value) : { ok: false, message: answer.reason };
    }
    default:
      return { ok: false, message: `没有 ${tool} 这个工具` };
  }
}
