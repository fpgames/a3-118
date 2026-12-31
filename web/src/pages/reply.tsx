import { useRef, useState } from "preact/hooks";
import { freshKey, type Api } from "../api/api.ts";
import type { Asked, OrderView } from "../generated/protocol.ts";
import { answerOf } from "../model/order.ts";
import { Big } from "../parts/button.tsx";
import { Tick } from "../parts/tick.tsx";

interface ReplyProps {
  readonly api: Api;
  readonly order: OrderView;
  readonly asked: Asked;
  readonly put: (order: OrderView) => void;
}

export function Reply({ api, order, asked, put }: ReplyProps) {
  const { number, question, choices = [] } = asked;
  const key = useRef(freshKey("cmd"));
  const [picked, setPicked] = useState<string>();
  const [words, setWords] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const note = answerOf(picked, words);
  const send = async (): Promise<void> => {
    setBusy(true);
    const answer = await api.command(order.number, key.current, { kind: "answer", number, note });
    setBusy(false);
    if (answer.kind === "ok") put(answer.value);
    else setProblem(answer.kind === "failed" ? answer.reason : "登录过期了，刷新页面重新登录");
  };
  const hint = choices.length > 0 ? "都不合适就自己写，也可以补充一句" : "写下你的决定";
  return (
    <section class="banner reply">
      <div>
        <h2>会话想问你</h2>
        <p class="asked">{question}</p>
      </div>
      {choices.length > 0 && (
        <div class="ticks" role="radiogroup" aria-label="选一个">
          {choices.map(({ label, about }) => (
            <Tick
              key={label}
              kind="radio"
              on={label === picked}
              title={label}
              about={about ?? ""}
              press={() => {
                setPicked(label === picked ? undefined : label);
              }}
            />
          ))}
        </div>
      )}
      <textarea
        rows={2}
        maxLength={900}
        placeholder={hint}
        aria-label={hint}
        value={words}
        onInput={(event) => {
          setWords(event.currentTarget.value);
        }}
      />
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="reply-foot">
        <p class="hint">答完它在原来的会话里接着做。</p>
        <Big disabled={busy || note === ""} onClick={() => void send()}>
          就这样
        </Big>
      </div>
    </section>
  );
}
