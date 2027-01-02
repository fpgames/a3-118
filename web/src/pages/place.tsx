import { useRef, useState } from "preact/hooks";
import { freshKey, type Api } from "../api/api.ts";
import type { OrderView, PipelineView } from "../generated/protocol.ts";
import { choices } from "../model/order.ts";
import { Big } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Field } from "../parts/field.tsx";
import { Picker } from "../parts/picker.tsx";

const FIELDS = [
  ["title", "一句话说要什么", 1, "会当成标题"],
  ["want", "要做什么", 4, "写清楚要的东西是什么样"],
  ["skip", "不做什么", 2, "没有就写「无」"],
  ["done", "怎么算做好", 3, "检查的人会照着这里一条条看"],
] as const;
const FOREMAN = { id: "foreman:", name: "工头来定", when: "", route: "工头看完再选", waiting: 0, busy: 0 };
type Part = (typeof FIELDS)[number][0];

interface PlaceProps {
  readonly api: Api;
  readonly pipelines: readonly PipelineView[];
  readonly foreman: boolean;
  readonly chosen: string;
  readonly placed: (order: OrderView) => void;
  readonly close: () => void;
}

export function Place({ api, pipelines, foreman, chosen, placed, close }: PlaceProps) {
  const key = useRef(freshKey("order"));
  const usual = pipelines.some((one) => one.id === chosen) ? chosen : (pipelines[0]?.id ?? "");
  const [pipeline, setPipeline] = useState(foreman ? FOREMAN.id : usual);
  const [words, setWords] = useState<Readonly<Record<Part, string>>>({
    title: "",
    want: "",
    skip: "",
    done: "",
  });
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const when = pipelines.find((one) => one.id === pipeline)?.when ?? "";
  const ready = FIELDS.every(([field]) => words[field].trim() !== "");
  const send = async (): Promise<void> => {
    setBusy(true);
    setProblem("");
    const answer = await api.place({
      key: key.current,
      pipeline: pipeline === FOREMAN.id ? null : pipeline,
      ...words,
    });
    setBusy(false);
    if (answer.kind === "ok") placed(answer.value);
    else setProblem(answer.kind === "failed" ? answer.reason : "登录过期了，刷新页面重新登录");
  };
  return (
    <Dialog
      title="下单"
      onClose={close}
      aside={<p>会放到 GitHub 上，别写密钥和本机路径。</p>}
      act={
        <Big disabled={busy || !ready || pipeline === ""} onClick={() => void send()}>
          {busy ? "正在下单" : "下单"}
        </Big>
      }
    >
      <Picker
        choices={[...(foreman ? [FOREMAN] : []), ...choices(pipelines, [])]}
        chosen={pipeline}
        choose={setPipeline}
      />
      {when !== "" && <p class="hint">{when}</p>}
      {FIELDS.map(([field, name, rows, example]) => (
        <Field key={field} name={name}>
          <textarea
            aria-label={name}
            rows={rows}
            placeholder={example}
            maxLength={field === "title" ? 60 : 2_000}
            value={words[field]}
            onInput={(event) => {
              const value = event.currentTarget.value;
              setWords({ ...words, [field]: field === "title" ? value.replaceAll("\n", " ") : value });
            }}
          />
        </Field>
      ))}
      {problem !== "" && <p class="problem">{problem}</p>}
    </Dialog>
  );
}
