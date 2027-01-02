import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { MachineView, Me, PipelineView } from "../generated/protocol.ts";
import { giving, isReady, lentTo, narrowed, preparation, readiness, takes } from "../model/project.ts";
import { Big } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Segments } from "../parts/field.tsx";
import { go, useNow } from "../parts/hooks.ts";
import { Icon, IconButton } from "../parts/icon.tsx";
import { Tick } from "../parts/tick.tsx";

interface ReadinessProps {
  readonly api: Api;
  readonly me: Me;
  readonly repo: string;
  readonly machines: readonly MachineView[];
  readonly pipelines: readonly PipelineView[];
  readonly refresh: () => Promise<void>;
  readonly removed: () => Promise<void>;
}

export function Readiness(props: ReadinessProps) {
  const { api, me, repo, machines, pipelines, refresh, removed } = props;
  const nowMs = useNow(1_000);
  const [asked, setAsked] = useState<"choose" | "remove">();
  const [picking, setPicking] = useState<string>();
  const [problem, setProblem] = useState("");
  const close = (): void => {
    setAsked(undefined);
  };
  const check = async (machine: string): Promise<void> => {
    const answer = await api.check(machine);
    setProblem(answer.kind === "ok" ? "" : why(answer));
    await refresh();
  };
  return (
    <main>
      <div class="head">
        <h1>机器</h1>
        {me.owner && (
          <div class="doings">
            <IconButton
              kind="sliders"
              label="选哪几台机器"
              onClick={() => {
                setAsked("choose");
              }}
            />
          </div>
        )}
      </div>
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="tiles">
        {machines.map((machine) => {
          const lent = lentTo(machine, repo);
          if (!lent) return null;
          const settled = lent.fit && lent.fit.state !== "checking" && machine.online;
          return (
            <section key={machine.machine} class={`tile ${machine.online ? "" : "away"}`}>
              <header>
                <span
                  class={`lamp ${machine.online ? (isReady(lent) ? "" : "held") : "off"}`}
                  role="img"
                  aria-label={readiness(machine, lent)}
                />
                <h2 title={readiness(machine, lent)}>{machine.machine}</h2>
                {settled && me.admin && (
                  <div class="doings">
                    <IconButton kind="refresh" label="再查一次" onClick={() => void check(machine.machine)} />
                  </div>
                )}
              </header>
              <ul class="prepared">
                {preparation(machine, lent, nowMs).map(({ name, state, note }) => (
                  <li key={name} class={state}>
                    {name}
                    {note !== undefined && <small>{note}</small>}
                  </li>
                ))}
              </ul>
              <p class="only" title="接哪些流水线">
                <Icon kind="flow" />
                {takes(lent, pipelines)}
                {me.owner && (
                  <IconButton
                    kind="sliders"
                    label="改接哪些流水线"
                    onClick={() => {
                      setPicking(machine.machine);
                    }}
                  />
                )}
              </p>
            </section>
          );
        })}
      </div>
      {machines.length === 0 && (
        <p class="empty">{me.owner ? "还没选机器" : "还没有给它机器，找工厂的主人。"}</p>
      )}
      {me.owner && (
        <p class="quiet">
          <button
            type="button"
            class="risky"
            onClick={() => {
              setAsked("remove");
            }}
          >
            移除这个项目
          </button>
        </p>
      )}
      {picking !== undefined && (
        <Pick
          api={api}
          repo={repo}
          machine={picking}
          machines={machines}
          pipelines={pipelines}
          refresh={refresh}
          close={() => {
            setPicking(undefined);
          }}
        />
      )}
      {asked === "choose" && <Choose api={api} repo={repo} refresh={refresh} close={close} />}
      {asked === "remove" && <Remove api={api} repo={repo} removed={removed} close={close} />}
    </main>
  );
}

interface ChooseProps {
  readonly api: Api;
  readonly repo: string;
  readonly refresh: () => Promise<void>;
  readonly close: () => void;
}

function Choose({ api, repo, refresh, close }: ChooseProps) {
  const [all, setAll] = useState<readonly MachineView[]>();
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [problem, setProblem] = useState("");
  useEffect(() => {
    void api.everyMachine().then((answer) => {
      if (answer.kind !== "ok") {
        setProblem(why(answer));
        return;
      }
      setAll(answer.value);
      setChosen(new Set(answer.value.filter((one) => lentTo(one, repo)).map(({ machine }) => machine)));
    });
  }, [api, repo]);
  const toggle = (machine: string): void => {
    const next = new Set(chosen);
    if (!next.delete(machine)) next.add(machine);
    setChosen(next);
  };
  const save = async (): Promise<void> => {
    const answer = await api.give(repo, giving(all ?? [], repo, chosen));
    if (answer.kind !== "ok") {
      setProblem(why(answer));
      return;
    }
    await refresh();
    close();
  };
  return (
    <Dialog title="给它用哪几台机器" onClose={close}>
      <div class="ticks">
        {all?.map((machine) => (
          <Tick
            key={machine.machine}
            kind="checkbox"
            on={chosen.has(machine.machine)}
            title={machine.machine}
            about={machine.online ? "在线" : "不在线"}
            press={() => {
              toggle(machine.machine);
            }}
          />
        ))}
      </div>
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        <Big disabled={!all} onClick={() => void save()}>
          就这几台
        </Big>
      </div>
    </Dialog>
  );
}

interface RemoveProps {
  readonly api: Api;
  readonly repo: string;
  readonly removed: () => Promise<void>;
  readonly close: () => void;
}

function Remove({ api, repo, removed, close }: RemoveProps) {
  const [problem, setProblem] = useState("");
  const send = async (): Promise<void> => {
    const answer = await api.shut(repo);
    if (answer.kind !== "ok") {
      setProblem(why(answer));
      return;
    }
    await removed();
    close();
    go("/projects");
  };
  return (
    <Dialog title={`移除 ${repo}`} danger onClose={close}>
      <p>GitHub 上的都不动，以后再加回来，原来的订单还在。</p>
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

interface PickProps extends ChooseProps {
  readonly machine: string;
  readonly machines: readonly MachineView[];
  readonly pipelines: readonly PipelineView[];
}

function Pick({ api, repo, machine, machines, pipelines, refresh, close }: PickProps) {
  const [problem, setProblem] = useState("");
  const about = machines.find((one) => one.machine === machine);
  const only = (about && lentTo(about, repo))?.pipelines ?? undefined;
  const set = async (next: readonly string[] | undefined): Promise<void> => {
    if (next?.length === 0) {
      setProblem("至少接一条流水线。都不想接，就在「选机器」里去掉它");
      return;
    }
    const answer = await api.give(repo, narrowed(machines, repo, machine, next));
    setProblem(answer.kind === "ok" ? "" : why(answer));
    await refresh();
  };
  return (
    <Dialog title={`${machine} 接哪些流水线`} onClose={close}>
      <Segments
        label="接哪些流水线"
        options={[
          { id: "all", name: "全部" },
          { id: "some", name: "只接选中的" },
        ]}
        chosen={only ? "some" : "all"}
        choose={(id) => void set(id === "all" ? undefined : pipelines.map((one) => one.id))}
      />
      {only && (
        <div class="ticks">
          {pipelines.map(({ id, name, when }) => (
            <Tick
              key={id}
              kind="checkbox"
              on={only.includes(id)}
              title={name}
              about={when}
              press={() => void set(only.includes(id) ? only.filter((one) => one !== id) : [...only, id])}
            />
          ))}
        </div>
      )}
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          好了
        </Big>
      </div>
    </Dialog>
  );
}
