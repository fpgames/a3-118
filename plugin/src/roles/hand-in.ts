import { z } from "zod";
import {
  type Author,
  Check,
  Offer,
  Pick,
  Verdict,
  type FileKind,
  type HandedIn,
  type Input,
  type Pushed,
  type Reply,
  type Ticket,
  type Work,
} from "../generated/protocol.ts";
import type { Saved } from "../cindy/cindy.ts";
import { AWAY, type Answer, type Delivery, type Link } from "../link/link.ts";
import type { Inspected, Sheet, Waited } from "./machine.ts";

const KIND_NAMES: Readonly<Record<FileKind, string>> = {
  image: "图片",
  video: "视频",
  model: "模型",
  document: "文档",
  code: "代码",
  other: "其他文件",
};

const HandIn = z.object({ run: z.string(), files: z.array(Offer).min(1) });
const About = z.object({ run: z.string() });
const Fetching = About.extend({ save_deposit: z.object({ token: z.string() }).optional() });
const Asking = About.extend({ question: z.string().min(1), choices: z.array(Pick).optional() });
const Deliver = z.object({
  run: z.string(),
  verdict: Verdict,
  note: z.string().min(1),
  checks: z.array(Check).optional(),
  title: z.string().min(1).optional(),
  pull: z.string().min(1).optional(),
});

export type ToolReply =
  { readonly ok: true; readonly result: unknown } | { readonly ok: false; readonly message: string };

const Sending = About.extend({ dir_deposit: z.object({ token: z.string() }).optional() });

export type Push = (run: string, session: string, ticket: string) => Promise<Answer<Pushed>>;
export type Save = (url: string, ticket: string, name: string) => Promise<Saved>;

export interface ToolNeeds {
  readonly link: Link;
  readonly session: string | undefined;
  readonly save: Save;
  readonly push: Push;
  readonly inspect: (run: string, session: string) => Promise<Inspected>;
  readonly sheet: (run: string, session: string) => Promise<Sheet>;
  readonly wait: (run: string) => Promise<Waited>;
  readonly asking: (run: string, session: string | undefined) => Promise<boolean>;
  readonly settled: (run: string) => void;
  readonly alive: (run: string) => void;
}

const ONLINE =
  "这些命令要联网。报 Could not resolve host 或连不上，是你的运行环境默认不让联网，不是链接坏了：申请权限再跑同一条命令（Codex 是给命令加上 sandbox_permissions: require_escalated），不要因此说做不了";
const WHERE =
  "先在工作目录里建一个 in 文件夹，里面放一个 .gitignore，内容是一个 *，再用 ghost_call 调一次 get_files，顶层的 save_dir 填这个文件夹的绝对路径。文件会直接存进去，不用自己下载";

const NO_SESSION = "Cindy 没有说是哪个会话在交，需要更新 Cindy";
const HOLD_ON: Readonly<Record<Exclude<Waited, "nobody">, string>> = {
  still:
    "你的命令没返回，是在等人点确认，工厂已经叫人了。工作区没有坏，这不算做不了。不要结束，也不要另开命令：接着等那条命令返回，每次等久一点，等到有结果再往下做",
  gone: "那张确认卡片没了，看那条命令的结果。成了就接着做。超时了是还没人来得及点，把同一条命令再跑一次，不算做不了。明说不允许，又没有别的办法，再交做不了",
};

const ASKED =
  "问题给下单的人了。现在就结束这一轮，不要等，也不要轮询。答案来了会发到这个会话里，收到再接着做";
const ASKED_FOR_MAIN =
  "问题给下单的人了。现在就停下，回报主会话一句「在等下单的人答」，不要等，也不要轮询。答案会先到主会话，由它转给你，收到再接着做";

const names = (kinds: readonly FileKind[]): string => kinds.map((kind) => KIND_NAMES[kind]).join("、");

const FOLDER = "里面先放一个 .gitignore，内容是一个 *，这样 git 不会管它";

const signing = (author: Author | null | undefined): string =>
  author ? `每次提交都带上 --author="${author.name} <${author.email}>"，作者写成下单的人。` : "";

const committing = (run: string, author?: Author | null): string => `
1. 在当前目录里改。只改这件活要改的，照项目自己的规矩跑过检查，再用 git commit 提交。git config user.email 是空的，就先在这个仓库里配上：git config user.name A3-118，git config user.email a3-118@users.noreply.github.com。${signing(author)}
2. 不要 git push，你没有权限，由工厂来推。
3. 建一个 out 文件夹，${FOLDER}。
4. 打包：git bundle create out/code.bundle HEAD --not --remotes
5. 用 ghost_call 调 A3-118 插件的 push_code，run 填 ${run}，顶层的 dir 填 out/code.bundle 的绝对路径。
6. 它不收就照原因改，改完从第 4 步重新来。之后又有新提交，也从第 4 步再来一次。`;

const PUSHED = "推上去了。还没交结论，做完再调用 deliver";

const showing = (page: string): string =>
  `PR 说明里要放图，就放这次提交里有的，写成 ![图上是什么](${page}/图在仓库里的路径?raw=true)。路径里的空格和中文要转成 %20 这样的写法。out 和 in 里的不会提交，图要放到项目自己放图的地方`;

const uploading = (run: string): string => `
1. 要交的文件都放进当前目录的 out 文件夹，${FOLDER}。不放中间文件，文件名看得出是什么。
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
- title、pull：PR 的标题和说明。任务单里要的时候才写，写完整的。

它不收就照原因改好再交。还没做完、在等协同时，不用交。命令只读写当前目录里的东西，碰外面的会停下来等人点确认，后面的命令都跟着卡住。能换不用确认的做法就换。命令一直不返回，多半就是在等人点，工厂会去叫人，接着等，不算做不了。

前面的节点交过文件时，这样拿：${WHERE}。run 也填 ${run}。

工作目录里没跟踪的 in、out 和 .claude 文件夹是工厂和 Cindy 放的，不算改了仓库，不用清理。`;

const asking = (run: string): string => `
任务单没说清、几种做法差别很大、要删东西或者要花钱，就问下单的人，不要自己猜。小事自己定，在 note 里说一声就行。

用 ghost_call 调 A3-118 插件的 ask_orderer，run 填 ${run}，question 写清要定什么、为什么，choices 给两三个能选的。一次只问一件。不要用 Cindy 自己的提问卡片，下单的人看不到。

问完就结束这一轮，不要等，也不要轮询。答案来了会发给你，收到再接着做。没听到答案，不能交结论。`;

export function briefing({ run, branch, expects, delivers, author }: Work): string {
  const parts: string[] = [];
  const files = (expects ?? []).filter((kind) => kind !== "code");
  if (expects?.includes("code") === true) parts.push(`## 怎么交代码\n${committing(run, author)}`);
  if (files.length > 0)
    parts.push(`这件活必须交：${names(files)}。每样至少一个，做完后这样交：\n${uploading(run)}`);
  if (delivers) parts.push(`## 怎么交结论\n${delivering(run)}`);
  if (delivers && branch !== "HEAD") parts.push(`## 有事要下单的人定\n${asking(run)}`);
  return parts.map((part) => `\n\n---\n\n${part}`).join("");
}

export function handing(run: string): string {
  return `

## 任务单怎么给协同会话

不用转述，它自己来取。协同会话的第一条任务只写这一句：

> 用 ghost_call 调 A3-118 插件的 get_task，run 填 ${run}，照它给的任务单做。

协同会话回报「在等下单的人答」，就先别结束协同，直接结束这一轮，什么都不用交。答案会发给你，一字不改转给它，不替下单的人答。

协同会话开不了，或者出错停下，才由主会话调用同一个插件的 deliver：run 填 ${run}，verdict 写 blocked，note 写报错的原话。在等协同时，不用交。`;
}

export function lacking(run: string, reason: string): string {
  return `${reason}。请补上，做法是：\n${uploading(run)}`;
}

export function nudge(run: string): string {
  return `${run} 还没有交结论。做完了就调用 A3-118 插件的 deliver。做不了也要交，verdict 写 blocked，说明缺什么。还在做，或者在等协同，就调用 not_yet，run 填 ${run}。`;
}

export function resume(run: string): string {
  return `${run} 还没做完。你刚才有条命令在等人点确认，还没点你就停下了，工作区没有坏。成了就接着做，没成就把同一条命令再跑一次，让确认卡片重新弹出来，然后一直等它返回，不要自己结束。做完调用 A3-118 插件的 deliver。`;
}

export const overheard = ({ run, text }: Reply): string =>
  `下单的人刚说：\n\n${text}\n\n照这个调整，接着做 ${run}。和原来的要求冲突时以它为准。`;

export function told({ run, by, text }: Reply, team: boolean): string {
  const next = team
    ? `把上面的话一字不改转给协同会话，让它接着做 ${run}。你不替它做，也不替它交。`
    : `照这个接着做 ${run}。做完调用 A3-118 插件的 deliver。`;
  return `${by} 答了你问的：\n\n${text}\n\n---\n\n${next}`;
}

function upload({ upload }: Ticket): string {
  if (!upload) return "已经交过，不用再传";
  const headers = upload.headers.map(({ name, value }) => `-H "${name}: ${value}"`).join(" ");
  return `curl -sS -o /dev/null -w "%{http_code}" -T "FILE" ${headers} "${upload.url}"`;
}

async function fetched(save: Save, ticket: string, { name, bytes, url }: Input): Promise<unknown> {
  const saved = await save(url, ticket, name);
  const whole = saved.kind === "saved" && saved.bytes === bytes;
  if (whole) return { name, saved: saved.name };
  const trouble = saved.kind === "saved" ? "只存下来一部分" : saved.reason;
  return { name, trouble, download: `curl -sS -o "${name}" "${url}"` };
}

async function fetchAll(save: Save, ticket: string, files: readonly Input[]): Promise<ToolReply> {
  const done: unknown[] = [];
  for (const file of files) done.push(await fetched(save, ticket, file));
  const note = `都在 save_dir 里，直接打开看。写着 trouble 的没存成，用它的命令自己下。${ONLINE}`;
  return { ok: true, result: { files: done, note } };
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
      return { ok: false, message: AWAY };
    case "incomplete":
    case "refused":
      return { ok: false, message: delivery.reason };
  }
}

export async function useTool(needs: ToolNeeds, tool: string, args: unknown): Promise<ToolReply> {
  const { link, session, save, push, inspect, sheet, wait, asking, settled, alive } = needs;
  if (tool !== "not_yet" && !(await link.ready())) return { ok: false, message: AWAY };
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
      const asked = Fetching.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      const { run, save_deposit } = asked.data;
      const answer = await link.inputs(run);
      if (!answer.ok) return { ok: false, message: answer.reason };
      const { files } = answer.value;
      if (files.length === 0) return { ok: true, result: { files, note: "前面没有交过文件" } };
      if (!save_deposit) return { ok: false, message: `前面交了 ${files.length} 个文件。${WHERE}` };
      return fetchAll(save, save_deposit.token, files);
    }
    case "get_task": {
      const asked = About.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      if (session === undefined) return { ok: false, message: NO_SESSION };
      const found = await sheet(asked.data.run, session);
      return found.ok ? { ok: true, result: { task: found.text } } : { ok: false, message: found.reason };
    }
    case "push_code": {
      const asked = Sending.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      if (session === undefined) return { ok: false, message: NO_SESSION };
      const { run, dir_deposit } = asked.data;
      if (!dir_deposit) return { ok: false, message: `没有收到代码包。做法是：\n${committing(run)}` };
      const answer = await push(run, session, dir_deposit.token);
      if (!answer.ok) return { ok: false, message: answer.reason };
      const { commits, files, added, removed, page } = answer.value;
      const size = `${commits} 个提交，${files} 个文件，加 ${added} 行，减 ${removed} 行`;
      const pictures = typeof page === "string" ? { pictures: showing(page) } : {};
      return { ok: true, result: { pushed: size, note: PUSHED, ...pictures } };
    }
    case "deliver": {
      const asked = Deliver.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      if (session === undefined) return { ok: false, message: NO_SESSION };
      const { run, ...result } = asked.data;
      const waited = result.verdict === "blocked" ? await wait(run) : "nobody";
      if (waited !== "nobody") return { ok: false, message: HOLD_ON[waited] };
      const inspected = await inspect(run, session);
      if (!inspected.ok) return { ok: false, message: inspected.reason };
      const used = inspected.used === undefined ? {} : { used: inspected.used };
      const delivery = await link.submit(run, { kind: "delivered", session, ...result, ...used });
      if (delivery.kind === "taken") settled(run);
      return received(delivery);
    }
    case "ask_orderer": {
      const asked = Asking.safeParse(args);
      if (!asked.success) return { ok: false, message: z.prettifyError(asked.error) };
      const { run, question, choices } = asked.data;
      const answer = await link.question(run, { question, ...(choices ? { choices } : {}) });
      if (!answer.ok) return { ok: false, message: answer.reason };
      return { ok: true, result: { note: (await asking(run, session)) ? ASKED : ASKED_FOR_MAIN } };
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
