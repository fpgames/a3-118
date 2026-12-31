import { useRef, useState } from "preact/hooks";
import { freshKey, type Api } from "../api/api.ts";
import type { Command, CommandKind, OrderView } from "../generated/protocol.ts";
import { Big } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";

export type Question = Exclude<CommandKind, "answer">;

interface Words {
  readonly title: string;
  readonly about: string;
  readonly note?: string;
  readonly yes: string;
}

const WORDS: Readonly<Record<Question, Words>> = {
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
  readonly put: (order: OrderView) => void;
  readonly close: () => void;
}

export function Ask({ api, order, question, put, close }: AskProps) {
  const words: Words =
    question === "retry" && order.review
      ? {
          title: "重新评审正式 PR",
          about: "如需补充材料，请先放到 PR 讨论里。工厂会新开独立会话，按当前版本重新评审。",
          yes: "重新评审",
        }
      : WORDS[question];
  const key = useRef(freshKey("cmd"));
  const steps = order.pipeline.steps;
  const at = steps.findIndex((step) => step.id === order.step);
  const targets = steps.filter((step, index) => !step.human && index <= at);
  const [to, setTo] = useState(targets.at(-1)?.id ?? "");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const command = (): Command => {
    switch (question) {
      case "approve":
      case "retry":
        return { kind: question, note };
      case "back":
        return { kind: "back", to, note };
      case "pause":
      case "resume":
      case "cancel":
      case "merge":
        return { kind: question };
    }
  };
  const send = async (): Promise<void> => {
    setBusy(true);
    const answer = await api.command(order.number, key.current, command());
    setBusy(false);
    if (answer.kind === "ok") {
      put(answer.value);
      close();
    } else setProblem(answer.kind === "failed" ? answer.reason : "登录过期了，刷新页面重新登录");
  };
  const danger = question === "cancel";
  return (
    <Dialog
      title={question === "merge" ? `合并 #${order.number}` : words.title}
      danger={danger}
      onClose={close}
    >
      {question === "merge" && <b>{order.title}</b>}
      <p>{words.about}</p>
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
        <Big
          tone={danger ? "danger" : "primary"}
          disabled={busy || (question === "back" && note.trim() === "")}
          onClick={() => void send()}
        >
          {words.yes}
        </Big>
      </div>
    </Dialog>
  );
}
