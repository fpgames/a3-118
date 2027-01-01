import { useRef, useState } from "preact/hooks";
import { freshKey, type Api } from "../api/api.ts";
import type { Command, CommandKind, OrderView, PipelineView } from "../generated/protocol.ts";
import { Big } from "../parts/button.tsx";
import { choices, isRouteOpen, isUnstarted } from "../model/order.ts";
import { Dialog } from "../parts/dialog.tsx";
import { Picker } from "../parts/picker.tsx";

export type Question = Exclude<CommandKind, "answer">;

interface Words {
  readonly title: string;
  readonly about: string;
  readonly note?: string;
  readonly yes: string;
}

const WORDS: Readonly<Record<Question, Words>> = {
  start: { title: "直接开工", about: "不等工头，照原话做。", yes: "开工" },
  hand: { title: "转给老单", about: "原话都带过去，这张单关掉。", yes: "转给它" },
  say: { title: "说一句", about: "交结果之前，它会先看到这句。", note: "想改什么，补什么", yes: "告诉它" },
  approve: {
    title: "满意，往下走",
    about: "有要交代的可以写一句，会原话带给下一个节点。",
    note: "可以不写",
    yes: "往下走",
  },
  back: {
    title: "退回去改",
    about: "原话会转给主会话，从选的节点重新往下走。",
    note: "哪里不对，要改成什么样",
    yes: "退回",
  },
  retry: {
    title: "重试这个节点",
    about: "同一个会话再做一次。缺的东西补上了，可以告诉它。",
    note: "可以不写",
    yes: "重试",
  },
  pause: { title: "暂停", about: "手上的节点做完就停住，不接着做下一个。", yes: "暂停" },
  resume: { title: "继续", about: "从停住的地方接着往下走。", yes: "继续" },
  merge: {
    title: "合并",
    about: "工厂会把 PR 合进主线，关掉 Issue，再清掉机器上的工作目录。合完就不能在这里撤回了。",
    yes: "合并",
  },
  cancel: { title: "撤销这张订单", about: "会关掉 Issue 和 PR，正在做的也不要了。", yes: "撤销订单" },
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

const spoken = (order: OrderView): Partial<Words> => {
  if (isUnstarted(order)) return { about: "工头会带着这句再看一遍。" };
  if (order.hearing) return { about: "插话：马上看到。排队：做完手上的再看。", yes: "插话" };
  return order.state.kind === "working" ? {} : { about: "开工时和需求一起交给它。" };
};

export function Ask({ api, order, question: asked, pipelines = [], target, put, close }: AskProps) {
  const late = asked === "say" && !order.can.includes("say") && order.can.includes("back");
  const question = late ? "back" : asked;
  const words: Words =
    question === "retry" && isUnstarted(order)
      ? { title: "再看一遍", about: "工头新开一个会话，重新看。", yes: "再看一遍" }
      : question === "retry" && order.review
        ? {
            title: "重新评审正式 PR",
            about: "如需补充材料，请先放到 PR 讨论里。工厂会新开独立会话，按当前版本重新评审。",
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
      case "pause":
      case "resume":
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
      danger={danger}
      onClose={close}
    >
      {question === "merge" && <b>{order.title}</b>}
      {question === "hand" && <b>{target?.title}</b>}
      <p>{late ? "它刚做完，改成退回。你写的还在。" : words.about}</p>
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
      <div class="dialog-foot">
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        {hearing && (
          <Big tone="secondary" disabled={busy || empty} onClick={() => void send(false)}>
            排队
          </Big>
        )}
        <Big tone={danger ? "danger" : "primary"} disabled={busy || empty} onClick={() => void send(hearing)}>
          {words.yes}
        </Big>
      </div>
    </Dialog>
  );
}
