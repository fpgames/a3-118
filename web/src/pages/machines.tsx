import { useState } from "preact/hooks";
import { why, type Answer, type Api } from "../api/api.ts";
import type { MachineView, PipelineView, Tuning } from "../generated/protocol.ts";
import { MOST_SLOTS, crew, modelText, projectText, standing, takes } from "../model/factory.ts";
import { clock } from "../model/order.ts";
import { Big, Small } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Count, Field, Segments } from "../parts/field.tsx";
import { go, useNow } from "../parts/hooks.ts";
import { Models } from "./models.tsx";

interface MachinesProps {
  readonly api: Api;
  readonly admin: boolean;
  readonly machines: readonly MachineView[];
  readonly pipelines: readonly PipelineView[];
  readonly refresh: () => void;
}

function lamp({ online, tuning, project }: MachineView): string {
  if (!online) return "off";
  return tuning.enabled && (project?.kind ?? "ready") === "ready" ? "" : "held";
}

type Asked = { readonly kind: "join" } | { readonly kind: "tune" | "remove"; readonly machine: string };

export function Machines({ api, admin, machines, pipelines, refresh }: MachinesProps) {
  const nowMs = useNow(1_000);
  const [asked, setAsked] = useState<Asked>();
  const [problem, setProblem] = useState("");
  const about =
    asked && "machine" in asked ? machines.find((one) => one.machine === asked.machine) : undefined;
  const close = (): void => {
    setAsked(undefined);
  };
  const tune = async (machine: MachineView, more: Partial<Tuning>): Promise<string | undefined> => {
    const answer = await api.tune(machine.machine, { ...machine.tuning, ...more });
    refresh();
    return answer.kind === "ok" ? undefined : why(answer);
  };
  return (
    <main>
      <div class="head">
        <h1>机器</h1>
        <p>{crew(machines)}</p>
        {admin && (
          <div class="doings">
            <Small
              onClick={() => {
                setAsked({ kind: "join" });
              }}
            >
              加一台机器
            </Small>
          </div>
        )}
      </div>
      {!admin && <p class="hint">只有仓库的管理员能改，你可以看。</p>}
      {problem !== "" && <p class="problem">{problem}</p>}
      {machines.map((machine) => (
        <section key={machine.machine} class={`machine ${machine.online ? "" : "away"}`}>
          <header>
            <span class={`lamp ${lamp(machine)}`} />
            <h2>{machine.machine}</h2>
            <span class="standing">{standing(machine, nowMs)}</span>
            {admin && (
              <div class="doings">
                <Small
                  onClick={() =>
                    void tune(machine, { enabled: !machine.tuning.enabled }).then((refused) => {
                      setProblem(refused ?? "");
                    })
                  }
                >
                  {machine.tuning.enabled ? "暂停接活" : "恢复接活"}
                </Small>
                <Small
                  onClick={() => {
                    setAsked({ kind: "tune", machine: machine.machine });
                  }}
                >
                  改设置
                </Small>
              </div>
            )}
          </header>
          <div class="machine-body">
            <div>
              <h3>正在做</h3>
              {machine.doing.length === 0 && <p class="hint">手上没有活</p>}
              {machine.doing.map((doing) => (
                <a
                  key={doing.order}
                  class="job"
                  href={`/o/${doing.order}`}
                  onClick={(event) => {
                    event.preventDefault();
                    go(`/o/${doing.order}`);
                  }}
                >
                  <span>#{doing.order}</span>
                  <b>{doing.title}</b>
                  <i>
                    {doing.step} · {doing.prompted ? "等你点" : clock(nowMs - doing.since_ms)}
                  </i>
                </a>
              ))}
            </div>
            <dl>
              <dt>项目</dt>
              <dd class={machine.project?.kind === "broken" ? "problem" : ""}>{projectText(machine)}</dd>
              <dt>同时最多做</dt>
              <dd>{machine.tuning.slots} 张</dd>
              <dt>接哪些流水线</dt>
              <dd>{takes(machine.tuning, pipelines)}</dd>
              <dt>默认模型</dt>
              <dd>{modelText(machine.tuning.model) ?? "跟着 Cindy 的默认"}</dd>
              <dt>插件版本</dt>
              <dd>{machine.version ?? "还不知道"}</dd>
            </dl>
          </div>
        </section>
      ))}
      {machines.length === 0 && <p class="empty">还没有机器。加一台装了 Cindy 的电脑，订单才有人做。</p>}
      {asked?.kind === "join" && <Join api={api} machines={machines} refresh={refresh} close={close} />}
      {asked?.kind === "tune" && about && (
        <Tune
          api={api}
          machine={about}
          pipelines={pipelines}
          tune={(more) => tune(about, more)}
          remove={() => {
            setAsked({ kind: "remove", machine: about.machine });
          }}
          close={close}
        />
      )}
      {asked?.kind === "remove" && about && (
        <Remove api={api} machine={about} refresh={refresh} close={close} />
      )}
    </main>
  );
}

interface CodeProps {
  readonly code: string;
  readonly online: boolean;
  readonly machine: string;
}

function Code({ code, online, machine }: CodeProps) {
  const [copied, setCopied] = useState("");
  const copy = (name: string, text: string) => (
    <div class="copy">
      <small>{name}</small>
      <code>{text}</code>
      <Small
        onClick={() =>
          void navigator.clipboard.writeText(text).then(() => {
            setCopied(name);
          })
        }
      >
        {copied === name ? "复制好了" : "复制"}
      </Small>
    </div>
  );
  return (
    <>
      <ol class="guide">
        <li>在那台电脑的 Cindy 里装上 A3-118 插件。</li>
        <li>打开插件的设置，把下面两样填进去，点「连接」。</li>
        <li>剩下的它自己来：把项目拉下来，在 Cindy 里建好，然后开始接活。</li>
      </ol>
      {copy("Server 地址", location.host)}
      {copy("接入码", code)}
      <p class={online ? "good" : "hint"}>
        {online ? `${machine} 连上了，可以接活了。` : "接入码只显示这一次。连上以后，这里会告诉你。"}
      </p>
    </>
  );
}

interface JoinProps {
  readonly api: Api;
  readonly machines: readonly MachineView[];
  readonly refresh: () => void;
  readonly close: () => void;
}

function Join({ api, machines, refresh, close }: JoinProps) {
  const [name, setName] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const send = async (): Promise<void> => {
    setBusy(true);
    const answer = await api.join(name.trim());
    setBusy(false);
    refresh();
    if (answer.kind === "ok") setCode(answer.value.code);
    else setProblem(why(answer));
  };
  const online = machines.some((machine) => machine.machine === name.trim() && machine.online);
  return (
    <Dialog title={code === "" ? "加一台机器" : `把 ${name.trim()} 接进来`} onClose={close}>
      {code === "" ? (
        <Field
          name="给它起个名字"
          flaw={problem === "" ? undefined : problem}
          hint="小写字母、数字和连字符，要带数字或连字符，比如 studio-2"
        >
          <input
            type="text"
            autocomplete="off"
            spellcheck={false}
            maxLength={32}
            aria-label="机器的名字"
            value={name}
            onInput={(event) => {
              setProblem("");
              setName(event.currentTarget.value.toLowerCase());
            }}
          />
        </Field>
      ) : (
        <Code code={code} online={online} machine={name.trim()} />
      )}
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          {code === "" ? "算了" : "好了"}
        </Big>
        {code === "" && (
          <Big disabled={busy || name.trim() === ""} onClick={() => void send()}>
            {busy ? "正在加" : "拿接入码"}
          </Big>
        )}
      </div>
    </Dialog>
  );
}

interface TuneProps {
  readonly api: Api;
  readonly machine: MachineView;
  readonly pipelines: readonly PipelineView[];
  readonly tune: (more: Partial<Tuning>) => Promise<string | undefined>;
  readonly remove: () => void;
  readonly close: () => void;
}

function Tune({ api, machine, pipelines, tune, remove, close }: TuneProps) {
  const { tuning, machine: name } = machine;
  const [problem, setProblem] = useState("");
  const [choosing, setChoosing] = useState(false);
  const [code, setCode] = useState("");
  const set = async (more: Partial<Tuning>): Promise<void> => {
    setProblem((await tune(more)) ?? "");
  };
  const only = tuning.pipelines ?? undefined;
  const toggle = (id: string): void => {
    const next = only?.includes(id) === true ? only.filter((one) => one !== id) : [...(only ?? []), id];
    if (next.length === 0) setProblem("至少接一条流水线。都不想接，就点「暂停接活」");
    else void set({ pipelines: next });
  };
  if (choosing)
    return (
      <Models
        api={api}
        machines={[machine]}
        machine={name}
        chosen={tuning.model}
        without="跟着 Cindy 的默认"
        choose={(model) => tune({ model: model ?? null })}
        close={() => {
          setChoosing(false);
        }}
      />
    );
  return (
    <Dialog title={`${name} 的设置`} onClose={close}>
      <p class="hint">改了马上生效，不用保存。</p>
      <Field name="同时最多做几张">
        <Count
          label="同时最多做几张"
          value={tuning.slots}
          from={1}
          to={MOST_SLOTS}
          change={(slots) => void set({ slots })}
        />
      </Field>
      <Field name="接哪些流水线">
        <Segments
          label="接哪些流水线"
          options={[
            { id: "all", name: "全部" },
            { id: "some", name: "只接选中的" },
          ]}
          chosen={only ? "some" : "all"}
          choose={(id) => void set({ pipelines: id === "all" ? null : pipelines.map((one) => one.id) })}
        />
        {only && (
          <div class="checks">
            {pipelines.map(({ id, name: title }) => (
              <label key={id}>
                <input
                  type="checkbox"
                  checked={only.includes(id)}
                  onChange={() => {
                    toggle(id);
                  }}
                />
                {title}
              </label>
            ))}
          </div>
        )}
      </Field>
      <Field name="默认模型" hint="没有单独选模型的步骤，都用它">
        <button
          type="button"
          class="picked"
          disabled={!machine.online}
          onClick={() => {
            setChoosing(true);
          }}
        >
          <b>{modelText(tuning.model) ?? "跟着 Cindy 的默认"}</b>
          <small>{machine.online ? "换一个" : "它离线了，看不到有哪些模型"}</small>
        </button>
      </Field>
      {code !== "" && <Code code={code} online={machine.online} machine={name} />}
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p class="quiet">
          <button
            type="button"
            onClick={() =>
              void api.rekey(name).then((answer: Answer<{ readonly code: string }>) => {
                if (answer.kind === "ok") setCode(answer.value.code);
                else setProblem(why(answer));
              })
            }
          >
            换接入码
          </button>
          <button type="button" class="risky" onClick={remove}>
            移除这台机器
          </button>
        </p>
        <Big tone="secondary" onClick={close}>
          好了
        </Big>
      </div>
    </Dialog>
  );
}

interface RemoveProps {
  readonly api: Api;
  readonly machine: MachineView;
  readonly refresh: () => void;
  readonly close: () => void;
}

function Remove({ api, machine, refresh, close }: RemoveProps) {
  const [problem, setProblem] = useState("");
  const send = async (): Promise<void> => {
    const answer = await api.remove(machine.machine);
    refresh();
    if (answer.kind === "ok") close();
    else setProblem(why(answer));
  };
  return (
    <Dialog title={`移除 ${machine.machine}`} danger onClose={close}>
      <p>接入码马上失效，它不会再接活。交到它手上还没做完的订单，会换一台机器、开新会话接着做。</p>
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        <Big tone="danger" onClick={() => void send()}>
          移除
        </Big>
      </div>
    </Dialog>
  );
}
