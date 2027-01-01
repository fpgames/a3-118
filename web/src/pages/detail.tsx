import { useEffect, useState } from "preact/hooks";
import type { Api } from "../api/api.ts";
import type { AttemptView, EventView, FileView, OrderView, PipelineView } from "../generated/protocol.ts";
import {
  amount,
  doorway,
  fileUrl,
  isUnstarted,
  moment,
  mood,
  returns,
  size,
  status,
  tell,
  verdict,
  worthTelling,
} from "../model/order.ts";
import { Big, Small } from "../parts/button.tsx";
import { useHere } from "../parts/here.ts";
import { go, useNow, usePhone } from "../parts/hooks.ts";
import { useSize } from "../parts/plate.tsx";
import { Ask, type Question } from "./ask.tsx";
import { Checks } from "./checks.tsx";
import { Flow } from "./flow.tsx";
import { Foreman } from "./foreman.tsx";
import { Reply } from "./reply.tsx";
import { Said } from "./said.tsx";

const ROOMY = 1_000;
const MARKS = { passed: ["通过", "good"], failed: ["没过", "bad"], untested: ["没测", "warn"] } as const;

interface DetailProps {
  readonly api: Api;
  readonly order: OrderView;
  readonly repo: string;
  readonly pipelines: readonly PipelineView[];
  readonly other: (number: number) => OrderView | undefined;
  readonly heard: number;
  readonly put: (order: OrderView) => void;
}

export function Detail({ api, order, repo, pipelines, other, heard, put }: DetailProps) {
  const here = useHere();
  const nowMs = useNow(1_000);
  const [question, setQuestion] = useState<Question>();
  const [picked, setPicked] = useState<string>();
  const { can, pipeline, state } = order;
  const latest = order.attempts.at(-1)?.step;
  const step = picked ?? (state.kind === "working" ? order.step : latest) ?? pipeline.steps[0]?.id ?? "";
  const ask = (next: Question): (() => void) => {
    return () => {
      setQuestion(next);
    };
  };
  const may = (kind: Question): boolean => can.includes(kind);
  return (
    <main class="detail">
      <div class="title">
        <button
          type="button"
          class="back"
          onClick={() => {
            go(here(`/p/${pipeline.id}`));
          }}
        >
          ‹ 看板
        </button>
        <h1>
          <em>#{order.number}</em>
          {order.title}
        </h1>
        <b class={`label ${mood(order)}`}>{status(order, nowMs)}</b>
        <div class="doings">
          <a class="small" href={`${repo}/issues/${order.number}`} target="_blank" rel="noreferrer">
            Issue
          </a>
          {typeof order.pull === "number" && (
            <a class="small" href={`${repo}/pull/${order.pull}`} target="_blank" rel="noreferrer">
              PR
            </a>
          )}
          {may("say") && <Small onClick={ask("say")}>说一句</Small>}
          {may("pause") && <Small onClick={ask("pause")}>暂停</Small>}
          {may("resume") && <Small onClick={ask("resume")}>继续</Small>}
          {may("cancel") && (
            <Small danger onClick={ask("cancel")}>
              撤销
            </Small>
          )}
        </div>
      </div>
      {order.ci && <Checks ci={order.ci} page={`${repo}/pull/${order.pull ?? ""}/checks`} />}
      <Banner order={order} ask={ask} />
      {isUnstarted(order) && (
        <Foreman
          order={order}
          repo={repo}
          nowMs={nowMs}
          pipeline={
            order.look?.picks === true
              ? undefined
              : pipelines.find(({ id }) => id === order.look?.advice?.pipeline)?.name
          }
          ask={ask}
        />
      )}
      {state.kind === "working" && state.asked && (
        <Reply key={state.asked.number} api={api} order={order} asked={state.asked} put={put} />
      )}
      <Said remarks={(order.remarks ?? []).filter(({ seen }) => !seen)} />
      <Flow order={order} nowMs={nowMs} chosen={step} choose={setPicked} />
      <div class="columns">
        <Work key={step} order={order} step={step} repo={repo} />
        <Side api={api} order={order} heard={heard} nowMs={nowMs} />
      </div>
      {question && (
        <Ask
          api={api}
          order={order}
          question={question}
          pipelines={pipelines}
          target={other(order.look?.advice?.about ?? 0)}
          put={put}
          close={() => {
            setQuestion(undefined);
          }}
        />
      )}
    </main>
  );
}

interface MergingProps {
  readonly order: OrderView;
  readonly ask: (question: Question) => () => void;
}

function Merging({ order: { merging, can }, ask }: MergingProps) {
  if (!merging?.problem)
    return (
      <section class="banner">
        <div>
          <h2>正在合并</h2>
          <p>{merging?.by} 点了合并。工厂正在把它合进主线，合好会自己变成「已合并」。</p>
        </div>
      </section>
    );
  return (
    <section class="banner bad">
      <div>
        <h2>没合上，等你处理</h2>
        <p>{merging.problem}</p>
      </div>
      <div class="doings">
        {can.includes("back") && <Small onClick={ask("back")}>写意见，退回</Small>}
        {can.includes("merge") && <Big onClick={ask("merge")}>再合一次</Big>}
      </div>
    </section>
  );
}

interface BannerProps {
  readonly order: OrderView;
  readonly ask: (question: Question) => () => void;
}

function Banner({ order, ask }: BannerProps) {
  const { state, can } = order;
  const name = order.pipeline.steps.find((step) => step.id === order.step)?.name ?? "";
  const phone = usePhone();
  const door = state.kind === "working" && state.prompt ? doorway(state.prompt, phone) : undefined;
  switch (state.kind) {
    case "looking":
    case "advised":
    case "waiting":
      return null;
    case "stopped":
      return (
        <section class="banner bad">
          <div>
            <h2>停在「{name}」，等你处理</h2>
            <p>{state.reason}</p>
          </div>
          <div class="doings">
            {can.includes("back") && <Small onClick={ask("back")}>退回到…</Small>}
            <Big onClick={ask("retry")}>重试</Big>
          </div>
        </section>
      );
    case "asking":
      return (
        <section class="banner">
          <div>
            <h2>「{name}」，等你看</h2>
            <p>看过前面交的东西，满意就往下走，不满意就写意见退回去。</p>
          </div>
          <div class="doings">
            <Small onClick={ask("back")}>写意见，退回</Small>
            <Big onClick={ask("approve")}>满意</Big>
          </div>
        </section>
      );
    case "ready":
      if (order.merging) return <Merging order={order} ask={ask} />;
      if (order.review) {
        const { status, ci, next, base, head, report, auto_merge: merge } = order.review;
        return (
          <section class="banner formal">
            <div>
              <h2>{status}</h2>
              {merge && <p>{ci || "正在查询正式 CI"} · 已授权自动合并</p>}
              {next && <p>{next}</p>}
              {head && (
                <p>
                  主线 {base?.slice(0, 10)} 提案 {head.slice(0, 10)}
                </p>
              )}
              {report && (
                <details>
                  <summary>查看 PR 评审报告</summary>
                  <p>{report}</p>
                </details>
              )}
            </div>
            <div class="doings">
              {can.includes("back") && <Small onClick={ask("back")}>退回开发</Small>}
              {can.includes("retry") && <Big onClick={ask("retry")}>重新评审</Big>}
              {can.includes("merge") && <Big onClick={ask("merge")}>合并</Big>}
            </div>
          </section>
        );
      }
      return (
        <section class="banner good">
          <div>
            <h2>全部做完了，等{can.includes("merge") ? "你" : "主人"}合并</h2>
            <p>
              {returns(order) > 0 ? `中间退回过 ${returns(order)} 次。` : ""}
              {can.includes("merge")
                ? "看过没问题就合并，工厂会把它合进主线。"
                : "只有工厂的主人能在这里合并。"}
            </p>
          </div>
          <div class="doings">
            {can.includes("back") && <Small onClick={ask("back")}>写意见，退回</Small>}
            {can.includes("merge") && <Big onClick={ask("merge")}>合并</Big>}
          </div>
        </section>
      );
    case "working":
      if (door === undefined) return null;
      return (
        <section class="banner">
          <div>
            <h2>
              「{name}」的会话停下来，{status(order, 0)}
            </h2>
            <p>会话在 {state.machine} 上弹了一张卡片。去 Cindy 里点掉，它就自己接着做，这里不用再操作。</p>
          </div>
          <div class="doings">
            <Big
              onClick={() => {
                location.assign(door);
              }}
            >
              去 Cindy 处理
            </Big>
          </div>
        </section>
      );
    case "opening":
    case "queued":
    case "recording":
    case "finishing":
    case "cancelling":
    case "merged":
    case "cancelled":
      return null;
  }
}

interface WorkProps {
  readonly order: OrderView;
  readonly step: string;
  readonly repo: string;
}

function Work({ order, step, repo }: WorkProps) {
  const own = order.attempts.filter((attempt) => attempt.step === step).toReversed();
  const reviews = order.attempts.filter((attempt) => attempt.back === step).toReversed();
  const all = [...own, ...reviews];
  const [chosen, setChosen] = useState<string>();
  const shown = all.find((attempt) => attempt.run === chosen) ?? all[0];
  const name = (id: string): string => order.pipeline.steps.find((step) => step.id === id)?.name ?? id;
  if (!shown)
    return (
      <section class="panel body">
        <p class="empty">「{name(step)}」还没有交过东西。</p>
      </section>
    );
  return (
    <section class="panel">
      <header class="panel-head">
        <h2>{name(step)}</h2>
        <div class="tries">
          {all.map((attempt) => (
            <button
              key={attempt.run}
              type="button"
              class={attempt === shown ? "on" : ""}
              onClick={() => {
                setChosen(attempt.run);
              }}
            >
              {attempt.step === step
                ? `第 ${attempt.number} 次`
                : `「${name(attempt.step)}」的意见 ${attempt.number}`}
              <em class={attempt.verdict}>{verdict(attempt)}</em>
            </button>
          ))}
        </div>
      </header>
      <Handed key={shown.run} attempt={shown} changes={`${repo}/pull/${order.pull ?? ""}/files`} />
    </section>
  );
}

interface HandedProps {
  readonly attempt: AttemptView;
  readonly changes: string;
}

function Handed({ attempt, changes }: HandedProps) {
  const { checks = [], code, files = [], note, run, used } = attempt;
  const seen = files.filter((file) => file.kind === "image" || file.kind === "video");
  const rest = files.filter((file) => !seen.includes(file));
  const [chosen, setChosen] = useState(seen[0]?.number);
  const main = seen.find((file) => file.number === chosen);
  const [ref, room] = useSize<HTMLDivElement>();
  const roomy = (room?.width ?? 0) >= ROOMY;
  const compared = roomy && seen.length > 1;
  const split = roomy && seen.length === 1 && checks.length + rest.length > 0;
  return (
    <div ref={ref} class={`body ${split ? "split" : ""}`}>
      {note !== "" && <p class="say">{note}</p>}
      {typeof used === "string" && <p class="hint">用的模型：{used}</p>}
      {code && (
        <a class="line" href={changes} target="_blank" rel="noreferrer">
          <span>
            看改了什么
            <small>{amount(code)}</small>
          </span>
          <b>去 GitHub</b>
        </a>
      )}
      <div>
        {compared && (
          <div class="gallery">
            {seen.map((file) => (
              <Look key={file.number} run={run} file={file} />
            ))}
          </div>
        )}
        {main && !compared && <Look key={main.number} run={run} file={main} />}
        {seen.length > 1 && !compared && (
          <div class="slots">
            {seen.map((file) => (
              <button
                key={file.number}
                type="button"
                class={file.number === chosen ? "on" : ""}
                title={file.name}
                onClick={() => {
                  setChosen(file.number);
                }}
              >
                {file.kind === "image" ? <img src={fileUrl(run, file)} alt={file.name} /> : <span>视频</span>}
              </button>
            ))}
          </div>
        )}
      </div>
      <div class={checks.length > 0 && rest.length > 0 ? "two" : ""}>
        {checks.length > 0 && (
          <section>
            <h2>检查结果</h2>
            {checks.map(({ what, verdict: how, note: more }, index) => (
              <div class="line" key={index}>
                <span>
                  {what}
                  {more !== undefined && more !== "" && <small>{more}</small>}
                </span>
                <b class={MARKS[how][1]}>{MARKS[how][0]}</b>
              </div>
            ))}
          </section>
        )}
        {rest.length > 0 && (
          <section>
            <h2>文件</h2>
            {rest.map((file) => (
              <a class="line" key={file.number} href={fileUrl(run, file)} target="_blank" rel="noreferrer">
                <span>{file.name}</span>
                <b>{size(file.bytes)}</b>
              </a>
            ))}
          </section>
        )}
      </div>
    </div>
  );
}

function Look({ run, file }: { readonly run: string; readonly file: FileView }) {
  const url = fileUrl(run, file);
  return (
    <figure>
      {file.kind === "video" ? (
        <video src={url} controls playsInline />
      ) : (
        <a href={url} target="_blank" rel="noreferrer">
          <img src={url} alt={file.name} />
        </a>
      )}
      <figcaption>
        {file.name} · {size(file.bytes)}
      </figcaption>
    </figure>
  );
}

interface SideProps {
  readonly api: Api;
  readonly order: OrderView;
  readonly heard: number;
  readonly nowMs: number;
}

function Side({ api, order, heard, nowMs }: SideProps) {
  const [events, setEvents] = useState<readonly EventView[]>([]);
  const [trouble, setTrouble] = useState("正在取…");
  const [tab, setTab] = useState<"news" | "words">("news");
  useEffect(() => {
    let current = true;
    void api.events(order.number).then((answer) => {
      if (!current) return;
      if (answer.kind === "ok") setEvents(answer.value);
      setTrouble(answer.kind === "failed" ? `没取到动态：${answer.reason}` : "");
    });
    return () => {
      current = false;
    };
  }, [api, order.number, heard]);
  const choice = (id: "news" | "words", name: string) => (
    <button
      type="button"
      class={tab === id ? "on" : ""}
      onClick={() => {
        setTab(id);
      }}
    >
      {name}
    </button>
  );
  return (
    <section class="panel side">
      <header class="panel-head">
        <div class="tries">
          {choice("news", "动态")}
          {choice("words", "下单原话")}
        </div>
      </header>
      <div class="body">
        {tab === "news" && trouble !== "" && <p class="hint">{trouble}</p>}
        {tab === "news"
          ? worthTelling(events).map((event, index) => (
              <div class={`event ${index === 0 && mood(order) !== "gone" ? "new" : ""}`} key={event.seq}>
                <time>{moment(event.at_ms, nowMs)}</time>
                <p>{tell(event, order)}</p>
              </div>
            ))
          : [
              ["要做什么", order.want],
              ["不做什么", order.skip],
              ["怎么算做好", order.done],
              ["谁下的单", order.by],
              ...(typeof order.look?.after === "number" ? [["接着哪张做", `#${order.look.after}`]] : []),
            ].map(([name, text]) => (
              <div class="word" key={name}>
                <h3>{name}</h3>
                <p>{text}</p>
              </div>
            ))}
        {tab === "words" && <Said remarks={order.remarks ?? []} />}
        {tab === "words" &&
          (order.answers ?? []).map(({ number, question, by, text }) => (
            <div class="word" key={number}>
              <h3>做的时候问过：{question}</h3>
              <p>
                {by} 答：{text}
              </p>
            </div>
          ))}
      </div>
    </section>
  );
}
