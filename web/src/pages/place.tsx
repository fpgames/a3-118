import { useRef, useState } from "preact/hooks";
import { freshKey, type Api } from "../api/api.ts";
import type { OrderView, PipelineView } from "../generated/protocol.ts";
import { Big } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";

const FIELDS = [
  ["title", "一句话说要什么", 1],
  ["want", "要做什么", 4],
  ["skip", "不做什么", 2],
  ["done", "怎么算做好", 3],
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
  const ready = FIELDS.every(([field]) => words[field].trim() !== "");
  const send = async (): Promise<void> => {
    setBusy(true);
    setProblem("");
    const answer = await api.place({ key: key.current, pipeline, ...words });
    setBusy(false);
    if (answer.kind === "ok") placed(answer.value);
    else setProblem(answer.kind === "failed" ? answer.reason : "登录过期了，刷新页面重新登录");
  };
  const about = pipelines.find((one) => one.id === pipeline);
  return (
    <Dialog title="下单" onClose={close}>
      <div class="choices" role="radiogroup" aria-label="走哪条流水线">
        {pipelines.map((one) => (
          <button
            key={one.id}
            type="button"
            role="radio"
            aria-checked={one.id === pipeline}
            class={one.id === pipeline ? "on" : ""}
            onClick={() => {
              setPipeline(one.id);
            }}
          >
            {one.name}
          </button>
        ))}
      </div>
      {about && (
        <p class="route">
          {about.steps.map((step) => step.name).join(" → ")}
          {about.when !== "" && <small>{about.when}</small>}
        </p>
      )}
      {FIELDS.map(([field, name, rows]) => (
        <label key={field}>
          {name}
          <textarea
            rows={rows}
            maxLength={field === "title" ? 60 : 2_000}
            value={words[field]}
            onInput={(event) => {
              const value = event.currentTarget.value;
              setWords({ ...words, [field]: field === "title" ? value.replaceAll("\n", " ") : value });
            }}
          />
        </label>
      ))}
      <p class="hint">没有不做的就写「无」。这些会放到 GitHub 上，别写密钥和本机路径。</p>
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        <Big disabled={busy || !ready || pipeline === ""} onClick={() => void send()}>
          {busy ? "正在下单" : "下单"}
        </Big>
      </div>
    </Dialog>
  );
}
