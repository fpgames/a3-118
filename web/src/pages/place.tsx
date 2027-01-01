import { useRef, useState } from "preact/hooks";
import { freshKey, type Api } from "../api/api.ts";
import type { AdviceView, OrderView, PipelineView } from "../generated/protocol.ts";
import { choices } from "../model/order.ts";
import { Big } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Picker } from "../parts/picker.tsx";
import { Advice } from "./advice.tsx";

const FIELDS = [
  ["title", "一句话说要什么", 1, "会当成标题"],
  ["want", "要做什么", 4, "写清楚要的东西是什么样"],
  ["skip", "不做什么", 2, "没有就写「无」"],
  ["done", "怎么算做好", 3, "检查的人会照着这里一条条看"],
] as const;
type Field = (typeof FIELDS)[number][0];

interface PlaceProps {
  readonly api: Api;
  readonly pipelines: readonly PipelineView[];
  readonly chosen: string;
  readonly placed: (order: OrderView) => void;
  readonly close: () => void;
}

export function Place({ api, pipelines, chosen, placed, close }: PlaceProps) {
  const key = useRef(freshKey("order"));
  const [pipeline, setPipeline] = useState(
    pipelines.some((one) => one.id === chosen) ? chosen : (pipelines[0]?.id ?? ""),
  );
  const [words, setWords] = useState<Readonly<Record<Field, string>>>({
    title: "",
    want: "",
    skip: "",
    done: "",
  });
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [advice, setAdvice] = useState<AdviceView>();
  const ready = FIELDS.every(([field]) => words[field].trim() !== "");
  const send = async (): Promise<void> => {
    setBusy(true);
    setProblem("");
    const order = { key: key.current, pipeline, ...words };
    if (advice === undefined) {
      const seen = await api.advise(order);
      const found = seen.kind === "ok" ? seen.value : undefined;
      if (seen.kind === "failed" || found?.problem || found?.concerns.length) {
        setAdvice(found ?? { concerns: [], problem: seen.kind === "failed" ? seen.reason : "" });
        setBusy(false);
        return;
      }
    }
    const answer = await api.place(order);
    setBusy(false);
    if (answer.kind === "ok") placed(answer.value);
    else setProblem(answer.kind === "failed" ? answer.reason : "登录过期了，刷新页面重新登录");
  };
  const change = (next: string): void => {
    setPipeline(next);
    const concerns = advice?.concerns.filter((concern) => concern.kind !== "pipeline") ?? [];
    setAdvice(concerns.length > 0 ? { concerns } : undefined);
  };
  return (
    <Dialog title="下单" onClose={close}>
      <Picker choices={choices(pipelines, [])} chosen={pipeline} choose={change} />
      <p class="hint">{pipelines.find((one) => one.id === pipeline)?.when}</p>
      {FIELDS.map(([field, name, rows, example]) => (
        <label key={field}>
          {name}
          <textarea
            rows={rows}
            placeholder={example}
            maxLength={field === "title" ? 60 : 2_000}
            value={words[field]}
            onInput={(event) => {
              const value = event.currentTarget.value;
              setAdvice(undefined);
              setWords({ ...words, [field]: field === "title" ? value.replaceAll("\n", " ") : value });
            }}
          />
        </label>
      ))}
      {advice && <Advice advice={advice} change={change} />}
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p>会放到 GitHub 上，别写密钥和本机路径。</p>
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        <Big disabled={busy || !ready || pipeline === ""} onClick={() => void send()}>
          {busy ? "稍等" : advice ? "照样下单" : "下单"}
        </Big>
      </div>
    </Dialog>
  );
}
