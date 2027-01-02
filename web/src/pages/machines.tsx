import { useState } from "preact/hooks";
import { why, type Answer, type Api } from "../api/api.ts";
import type { KnockView, MachineView, NetworkView, Renewal, Tuning } from "../generated/protocol.ts";
import { USUAL_LIMIT, away, freeName, modelText, standing } from "../model/factory.ts";
import { clock } from "../model/order.ts";
import { isReady, owner, readiness, short } from "../model/project.ts";
import { Big } from "../parts/button.tsx";
import { CopyChip } from "../parts/copy.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Face } from "../parts/face.tsx";
import { Count, Field, Segments } from "../parts/field.tsx";
import { within } from "../parts/here.ts";
import { go, useNow } from "../parts/hooks.ts";
import type { Knocks } from "../parts/knocks.ts";
import { Icon, IconButton } from "../parts/icon.tsx";
import { Light } from "../parts/light.tsx";
import { Begin } from "./begin.tsx";
import { Models } from "./models.tsx";

interface MachinesProps {
  readonly api: Api;
  readonly machines: readonly MachineView[] | undefined;
  readonly knocks: Knocks;
  readonly idle: boolean;
  readonly refresh: () => void;
}

const MARKET = { source: "fpgames/a3-118", ref: "plugin" } as const;

function lamp({ online, tuning, projects }: MachineView): string {
  if (!online) return "off";
  return tuning.enabled && projects.some(isReady) ? "" : "held";
}

type Asked = { readonly kind: "join" } | { readonly kind: "tune" | "remove"; readonly machine: string };

export function Machines({ api, machines, knocks, idle, refresh }: MachinesProps) {
  const [asked, setAsked] = useState<Asked>();
  const [problem, setProblem] = useState("");
  const [chosen, setChosen] = useState<KnockView>();
  const [busy, setBusy] = useState(false);
  const { waiting, drop, again } = knocks;
  if (!machines || !waiting)
    return (
      <main>
        <div class="head">
          <h1>机器</h1>
        </div>
      </main>
    );
  const empty = machines.length === 0;
  const about =
    asked && "machine" in asked ? machines.find((one) => one.machine === asked.machine) : undefined;
  const close = (): void => {
    setAsked(undefined);
  };
  const tell = (answer: Answer<unknown>): void => {
    setProblem(answer.kind === "ok" ? "" : why(answer));
  };
  const tune = async (machine: MachineView, more: Partial<Tuning>): Promise<string | undefined> => {
    const answer = await api.tune(machine.machine, { ...machine.tuning, ...more });
    refresh();
    return answer.kind === "ok" ? undefined : why(answer);
  };
  const look = async (): Promise<void> => {
    setBusy(true);
    refresh();
    tell(await again());
    setBusy(false);
  };
  return (
    <main>
      <div class="head">
        <h1>机器</h1>
        <div class="doings">
          <IconButton
            kind="refresh"
            label="刷新，刚才不要的也找回来"
            busy={busy}
            onClick={() => void look()}
          />
          {!empty && (
            <IconButton
              kind="plus"
              label="加一台机器"
              onClick={() => {
                setAsked({ kind: "join" });
              }}
            />
          )}
        </div>
      </div>
      {problem !== "" && <p class="problem">{problem}</p>}
      {!empty && idle && (
        <Begin now="project" done={["machine"]}>
          <Big
            onClick={() => {
              go("/projects/add");
            }}
          >
            加一个项目
          </Big>
        </Begin>
      )}
      {empty && waiting.length === 0 && (
        <section class="panel howto">
          <HowTo />
          <p class="expecting">
            <Light kind="running" />
            等它来敲门
          </p>
        </section>
      )}
      <div class="tiles">
        {waiting.map((one) => (
          <Stranger
            key={one.number}
            knock={one}
            refuse={() =>
              void api.turnAway(one.number).then((answer) => {
                tell(answer);
                if (answer.kind === "ok") drop(one.number);
              })
            }
            agree={() => {
              setChosen(one);
            }}
          />
        ))}
        {machines.map((machine) => (
          <Machine
            key={machine.machine}
            machine={machine}
            tune={(more) =>
              void tune(machine, more).then((refused) => {
                setProblem(refused ?? "");
              })
            }
            open={() => {
              setAsked({ kind: "tune", machine: machine.machine });
            }}
          />
        ))}
      </div>
      {chosen !== undefined && (
        <Admit
          api={api}
          knock={chosen}
          usual={freeName(
            machines.map(({ machine }) => machine),
            chosen.name,
          )}
          done={() => {
            drop(chosen.number);
            refresh();
          }}
          close={() => {
            setChosen(undefined);
          }}
        />
      )}
      {asked?.kind === "join" && <Guide close={close} />}
      {asked?.kind === "tune" && about && (
        <Tune
          api={api}
          machine={about}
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

interface StrangerProps {
  readonly knock: KnockView;
  readonly refuse: () => void;
  readonly agree: () => void;
}

function Stranger({ knock: { number, name }, refuse, agree }: StrangerProps) {
  return (
    <section class="tile knock" aria-label={`${name ?? number} 想接进来`}>
      <header>
        <Icon kind="monitor" />
        {typeof name === "string" ? (
          <div>
            <h2>{name}</h2>
            <small class="number">{number}</small>
          </div>
        ) : (
          <div>
            <h2 class="number">{number}</h2>
            <small>更新插件后显示电脑名</small>
          </div>
        )}
      </header>
      <footer>
        <IconButton kind="cross" label="不要" onClick={refuse} />
        <Big onClick={agree}>同意</Big>
      </footer>
    </section>
  );
}

const RENEWALS: Readonly<Record<Renewal, { readonly says: string; readonly look: string }>> = {
  next: { says: "做完手上的就更新插件", look: "" },
  going: { says: "正在更新插件，更新完才接活", look: "going" },
  stuck: { says: "更新插件以后没连回来，先不更新别的机器", look: "shaky" },
  failing: { says: "插件自动更新没成，去这台电脑的 Cindy 插件页看看", look: "shaky" },
};

const date = new Intl.DateTimeFormat("zh-CN", {
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  hour12: false,
});

function dropped({ reconnects, disconnected_at_ms: last }: NetworkView): string {
  const times = `工厂这次启动以来断线重连 ${reconnects} 次`;
  return typeof last === "number" ? `${times}，最近一次 ${date.format(last)}` : times;
}

interface MachineProps {
  readonly machine: MachineView;
  readonly tune: (more: Partial<Tuning>) => void;
  readonly open: () => void;
}

const follow =
  (path: string) =>
  (event: MouseEvent): void => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    go(path);
  };

function Machine({ machine, tune, open }: MachineProps) {
  const nowMs = useNow(1_000);
  const { tuning, machine: name, online, doing, projects, version, network, renewal } = machine;
  const [foreman, gone] = [tuning.foreman === true, away(machine, nowMs)];
  return (
    <section class={`tile ${online ? "" : "away"}`}>
      <header>
        <span class={`lamp ${lamp(machine)}`} role="img" aria-label={standing(machine, nowMs)} />
        <h2 title={standing(machine, nowMs)}>{name}</h2>
        {gone !== undefined && <small>{gone}</small>}
        <div class="doings">
          <IconButton
            kind="eye"
            label={foreman ? "是工头，点一下不当了" : "当工头：新订单开工前由它先看一遍"}
            on={foreman}
            onClick={() => {
              tune({ foreman: !foreman });
            }}
          />
          <IconButton
            kind={tuning.enabled ? "pause" : "play"}
            label={tuning.enabled ? "暂停接活" : "恢复接活"}
            onClick={() => {
              tune({ enabled: !tuning.enabled });
            }}
          />
          <IconButton kind="sliders" label={`${name} 的设置`} onClick={open} />
        </div>
      </header>
      <div class="jobs">
        {doing.map((job) => {
          const path = within(job.repo ?? "", `/o/${job.order}`);
          const state = job.prompted ? "在等你" : online ? "正在做" : "等它连上";
          return (
            <a
              key={path}
              class={job.prompted ? "yours" : ""}
              href={path}
              title={`${state}：${job.step}`}
              onClick={follow(path)}
            >
              <Light kind={job.prompted ? "waiting" : online ? "running" : "unknown"} label={state} />
              <b>{job.title}</b>
              <i>{clock(nowMs - job.since_ms)}</i>
            </a>
          );
        })}
      </div>
      {projects.length > 0 && (
        <div class="lents">
          {projects.map((lent) => (
            <a
              key={lent.repo}
              class={isReady(lent) ? "" : "held"}
              href={within(lent.repo, "/machines")}
              title={`${lent.repo}，${readiness(machine, lent)}`}
              onClick={follow(within(lent.repo, "/machines"))}
            >
              <Face login={owner(lent.repo)} />
              {short(lent.repo)}
            </a>
          ))}
        </div>
      )}
      <ul class="facts">
        <li title="同时做几张">
          <Icon kind="layers" />
          {typeof tuning.slots === "number" ? tuning.slots : "∞"}
        </li>
        <li title="默认模型">
          <Icon kind="chip" />
          {modelText(tuning.model) ?? "默认"}
        </li>
        <li title="插件版本">
          <Icon kind="plug" />
          {version ?? "?"}
        </li>
        {renewal != null && (
          <li
            class={RENEWALS[renewal].look}
            title={RENEWALS[renewal].says}
            aria-label={RENEWALS[renewal].says}
          >
            <Icon kind="refresh" />
          </li>
        )}
        {online && network?.round_trip_ms != null && (
          <li title="延迟，包括插件处理的时间">
            <Icon kind="pulse" />
            {network.round_trip_ms || "<1"} ms
          </li>
        )}
        {network != null && network.reconnects > 0 && (
          <li class="shaky" title={dropped(network)}>
            <Icon kind="broken" />
            {network.reconnects}
          </li>
        )}
      </ul>
    </section>
  );
}

interface GuideProps {
  readonly close: () => void;
}

function HowTo() {
  return (
    <ol class="ways">
      <li>
        <Icon kind="monitor" />
        <b>装 Git 和 Cindy</b>
      </li>
      <li>
        <Icon kind="plug" />
        <b>添加插件市场，装 A3-118</b>
        <CopyChip named label="来源" text={MARKET.source} />
        <CopyChip named label="Git 引用" text={MARKET.ref} />
      </li>
      <li>
        <Icon kind="link" />
        <b>在插件设置里连接</b>
        <CopyChip label="工厂的地址" text={location.host} />
      </li>
    </ol>
  );
}

function Guide({ close }: GuideProps) {
  return (
    <Dialog title="加一台机器" wide onClose={close}>
      <HowTo />
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          好了
        </Big>
      </div>
    </Dialog>
  );
}

interface AdmitProps {
  readonly api: Api;
  readonly knock: KnockView;
  readonly usual: string;
  readonly done: () => void;
  readonly close: () => void;
}

function Admit({ api, knock: { number, name: computer }, usual, done, close }: AdmitProps) {
  const [name, setName] = useState(usual);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const send = async (): Promise<void> => {
    setBusy(true);
    const answer = await api.admit(number, name.trim());
    setBusy(false);
    if (answer.kind !== "ok") {
      setProblem(why(answer));
      return;
    }
    done();
    close();
  };
  return (
    <Dialog title={computer ?? number} onClose={close}>
      <p>那台电脑的插件设置里也是 {number}，再点同意。</p>
      <Field name="名字" flaw={problem === "" ? undefined : problem} hint="小写字母、数字和连字符">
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
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        <Big disabled={busy || name.trim() === ""} onClick={() => void send()}>
          {busy ? "正在接" : "同意"}
        </Big>
      </div>
    </Dialog>
  );
}

interface TuneProps {
  readonly api: Api;
  readonly machine: MachineView;
  readonly tune: (more: Partial<Tuning>) => Promise<string | undefined>;
  readonly remove: () => void;
  readonly close: () => void;
}

function Tune({ api, machine, tune, remove, close }: TuneProps) {
  const { tuning, machine: name } = machine;
  const [problem, setProblem] = useState("");
  const [choosing, setChoosing] = useState(false);
  const capped = typeof tuning.slots === "number";
  const set = async (more: Partial<Tuning>): Promise<void> => {
    setProblem((await tune(more)) ?? "");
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
      <Field name="同时做几张">
        <Segments
          label="同时做几张"
          options={[
            { id: "free", name: "不限" },
            { id: "capped", name: "设个上限" },
          ]}
          chosen={capped ? "capped" : "free"}
          choose={(id) => void set({ slots: id === "free" ? null : (tuning.slots ?? USUAL_LIMIT) })}
        />
        {capped && (
          <Count
            label="最多几张"
            value={tuning.slots ?? USUAL_LIMIT}
            from={1}
            to={Infinity}
            change={(slots) => void set({ slots })}
          />
        )}
      </Field>
      <Field name="默认模型">
        <button
          type="button"
          class="picked"
          disabled={!machine.online}
          onClick={() => {
            setChoosing(true);
          }}
        >
          <b>{modelText(tuning.model) ?? "跟着 Cindy 的默认"}</b>
          <small>{machine.online ? "换一个" : "离线"}</small>
        </button>
      </Field>
      {tuning.full_access != null && (
        <Field
          name="完全访问"
          hint="允许后，给它用的项目能让会话动这台电脑上的任何东西。关掉不会中断已经开始的。"
        >
          <div class="checks">
            <label>
              <input
                type="checkbox"
                checked={tuning.full_access}
                onChange={(event) => void set({ full_access: event.currentTarget.checked })}
              />
              允许项目申请完全访问
            </label>
          </div>
        </Field>
      )}
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p class="quiet">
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
      <p>手上没做完的订单会换一台机器接着做。</p>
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
