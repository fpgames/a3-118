import { useRef, useState } from "preact/hooks";
import { freshKey, type Api } from "../api/api.ts";
import type { Command, CommandKind, OrderView, PipelineView } from "../generated/protocol.ts";
import { Big } from "../parts/button.tsx";
import { choices, isRouteOpen, isUnstarted } from "../model/order.ts";
import { Dialog } from "../parts/dialog.tsx";
import { Picker } from "../parts/picker.tsx";

export type Question = Exclude<CommandKind, "answer" | "pause" | "resume">;

interface Words {
  readonly title: string;
  readonly about?: string;
  readonly note?: string;
  readonly yes: string;
}

const HEARING = "插话马上看到，排队等做完手上的再看。";
const WORDS: Readonly<Record<Question, Words>> = {
  start: { title: "直接开工", yes: "开工" },
  hand: { title: "转给老单", about: "原话都带过去，这张单关掉。", yes: "转给它" },
  say: { title: "说一句", note: "想改什么，补什么", yes: "告诉它" },
  approve: { title: "满意", note: "有要交代的写这里，可以不写", yes: "往下走" },
  back: { title: "退回", note: "哪里不对，要改成什么样", yes: "退回" },
  retry: { title: "重试", note: "补上了什么，可以不写", yes: "重试" },
  merge: { title: "合并", about: "合进主线以后，在这里撤不回来。", yes: "合并" },
  cancel: { title: "撤销", about: "Issue 和 PR 会关掉，做到一半的不要了。", yes: "撤销" },
};

interface AskProps {
  readonly api: Api;
  readonly order: OrderView;
  readonly question: Question;
  readonly pipelines?: readonly PipelineView[];
  readonly target?: OrderView | undefined;
  readonly put: (order: OrderView) => void;
  readonly close: () => void;
}

const handed = (target: OrderView | undefined): Partial<Words> => {
  if (target === undefined) return {};
  const title = `转给 #${target.number}`;
  if (target.hearing) return { title, yes: "插话" };
  return target.can.includes("say") ? { title } : { title, yes: "退回去改" };
};

const spoken = (order: OrderView): Partial<Words> =>
  order.hearing === true && !isUnstarted(order) ? { about: HEARING, yes: "插话" } : {};

export function Ask({ api, order, question: asked, pipelines = [], target, put, close }: AskProps) {
  const late = asked === "say" && !order.can.includes("say") && order.can.includes("back");
  const question = late ? "back" : asked;
  const words: Words =
    question === "retry" && isUnstarted(order)
      ? { title: "工头再看一遍", yes: "再看一遍" }
      : question === "retry" && order.review
        ? {
            title: "重新评审",
            about: "要补充材料，先写到 PR 的讨论里。",
            yes: "重新评审",
          }
        : {
            ...WORDS[question],
            ...(question === "say" ? spoken(order) : question === "hand" ? handed(target) : {}),
          };
  const key = useRef(freshKey("cmd"));
  const steps = order.pipeline.steps;
  const at = steps.findIndex((step) => step.id === order.step);
  const targets = steps.filter((step, index) => !step.human && index <= at);
  const [picked, setTo] = useState<string>();
  const to = picked ?? targets.at(-1)?.id ?? "";
  const [route, setRoute] = useState(
    order.look?.advice?.pipeline ?? (isRouteOpen(order) ? "" : order.pipeline.id),
  );
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const command = (now: boolean): Command => {
    switch (question) {
      case "approve":
      case "retry":
        return { kind: question, note };
      case "back":
        return { kind: "back", to, note };
      case "say":
        return { kind: "say", note, now };
      case "start":
        return { kind: "start", pipeline: route };
      case "hand":
        return { kind: "hand", to: target?.number ?? 0, now };
      case "cancel":
      case "merge":
        return { kind: question };
    }
  };
  const send = async (now: boolean): Promise<void> => {
    setBusy(true);
    const answer = await api.command(order.number, key.current, command(now));
    setBusy(false);
    if (answer.kind === "ok") {
      put(answer.value);
      close();
    } else setProblem(answer.kind === "failed" ? answer.reason : "登录过期了，刷新页面重新登录");
  };
  const danger = question === "cancel";
  const deaf = target === undefined || !(target.can.includes("say") || target.can.includes("back"));
  const empty =
    ((question === "back" || question === "say") && note.trim() === "") ||
    (question === "start" && route === "") ||
    (question === "hand" && deaf);
  const hearing = (question === "hand" ? target : question === "say" ? order : undefined)?.hearing === true;
  return (
    <Dialog
      title={question === "merge" ? `合并 #${order.number}` : words.title}
      size={words.note === undefined && question !== "start" ? "narrow" : undefined}
      danger={danger}
      onClose={close}
      act={
        <>
          {hearing && (
            <Big tone="secondary" disabled={busy || empty} onClick={() => void send(false)}>
              排队
            </Big>
          )}
          <Big
            tone={danger ? "danger" : "primary"}
            disabled={busy || empty}
            onClick={() => void send(hearing)}
          >
            {words.yes}
          </Big>
        </>
      }
    >
      {question === "merge" && <b>{order.title}</b>}
      {question === "hand" && <b>{target?.title}</b>}
      {(late || words.about !== undefined) && (
        <p>{late ? "它刚做完，改成退回。你写的还在。" : words.about}</p>
      )}
      {question === "start" && <Picker choices={choices(pipelines, [])} chosen={route} choose={setRoute} />}
      {question === "hand" && deaf && <p class="problem">它现在接不了意见，等它停下来或者合并后再说。</p>}
      {question === "back" && (
        <div class="choices" role="radiogroup" aria-label="退回到哪个节点">
          {targets.map((step) => (
            <button
              key={step.id}
              type="button"
              role="radio"
              aria-checked={step.id === to}
              class={step.id === to ? "on" : ""}
              onClick={() => {
                setTo(step.id);
              }}
            >
              {step.name}
            </button>
          ))}
        </div>
      )}
      {words.note !== undefined && (
        <textarea
          rows={4}
          maxLength={900}
          placeholder={words.note}
          aria-label={words.note}
          value={note}
          onInput={(event) => {
            setNote(event.currentTarget.value);
          }}
        />
      )}
      {problem !== "" && <p class="problem">{problem}</p>}
    </Dialog>
  );
}
