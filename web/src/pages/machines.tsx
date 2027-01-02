import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { KnockView, MachineView, Tuning } from "../generated/protocol.ts";
import { USUAL_LIMIT, crew, freeName, modelText, slotsText, standing } from "../model/factory.ts";
import { clock } from "../model/order.ts";
import { isReady, readiness, short } from "../model/project.ts";
import { Sign } from "../parts/sign.tsx";
import { Big, Small } from "../parts/button.tsx";
import { Copy } from "../parts/copy.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Count, Field, Segments } from "../parts/field.tsx";
import { within } from "../parts/here.ts";
import { go, useNow } from "../parts/hooks.ts";
import { Begin } from "./begin.tsx";
import { Models } from "./models.tsx";

interface MachinesProps {
  readonly api: Api;
  readonly machines: readonly MachineView[];
  readonly idle: boolean;
  readonly refresh: () => void;
}

const LOOK_AGAIN_MS = 3_000;
const PLUGIN = "https://github.com/fpgames/a3-118";

function lamp({ online, tuning, projects }: MachineView): string {
  if (!online) return "off";
  return tuning.enabled && projects.some(isReady) ? "" : "held";
}

type Asked = { readonly kind: "join" } | { readonly kind: "tune" | "remove"; readonly machine: string };

export function Machines({ api, machines, idle, refresh }: MachinesProps) {
  const empty = machines.length === 0;
  const led = machines.some(({ tuning }) => tuning.foreman === true);
  const nowMs = useNow(1_000);
  const [asked, setAsked] = useState<Asked>();
  const [problem, setProblem] = useState("");
  const [knocking, setKnocking] = useState(false);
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
        {!empty && (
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
      {problem !== "" && <p class="problem">{problem}</p>}
      {empty && knocking && (
        <Begin now="machine" title="有电脑来敲门了" hint="和那台电脑插件设置里的短号一样，就点同意。" />
      )}
      <Knocks
        api={api}
        names={machines.map(({ machine }) => machine)}
        knocking={setKnocking}
        refresh={refresh}
      />
      {empty && !knocking && (
        <Begin now="machine" title="在那台电脑上做">
          <HowTo />
          <p class="expecting">
            <span class="lamp held" />
            等它来敲门，来了会显示在这一页
          </p>
        </Begin>
      )}
      {!empty && idle && (
        <Begin now="project" title="电脑接好了，再加一个项目">
          <Big
            onClick={() => {
              go("/projects/add");
            }}
          >
            加一个项目
          </Big>
        </Begin>
      )}
      {!empty && !led && (
        <p class="hint tip">还没有工头。挑一台一直开着的，新订单开工前先由它看一遍。不挑也行。</p>
      )}
      {machines.map((machine) => (
        <section key={machine.machine} class={`machine ${machine.online ? "" : "away"}`}>
          <header>
            <span class={`lamp ${lamp(machine)}`} />
            <h2>{machine.machine}</h2>
            {machine.tuning.foreman === true && (
              <b class="badge">
                <Sign kind="look" />
                工头
              </b>
            )}
            <span class="standing">{standing(machine, nowMs)}</span>
            <div class="doings">
              <Small
                onClick={() =>
                  void tune(machine, { foreman: machine.tuning.foreman !== true }).then((refused) => {
                    setProblem(refused ?? "");
                  })
                }
              >
                {machine.tuning.foreman === true ? "不当工头" : "当工头"}
              </Small>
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
          </header>
          <div class="machine-body">
            <div>
              <h3>正在做</h3>
              {machine.doing.length === 0 && <p class="hint">手上没有活</p>}
              {machine.doing.map((doing) => (
                <a
                  key={`${doing.repo ?? ""} ${doing.order}`}
                  class="job"
                  href={within(doing.repo ?? "", `/o/${doing.order}`)}
                  onClick={(event) => {
                    event.preventDefault();
                    go(within(doing.repo ?? "", `/o/${doing.order}`));
                  }}
                >
                  <span>#{doing.order}</span>
                  <b>{doing.title}</b>
                  <i>
                    {doing.repo ? `${short(doing.repo)} · ` : ""}
                    {doing.step} · {doing.prompted ? "在等人" : clock(nowMs - doing.since_ms)}
                  </i>
                </a>
              ))}
            </div>
            <dl>
              <dt>给哪些项目用</dt>
              <dd>
                {machine.projects.length === 0 && "还没有给哪个项目用"}
                {machine.projects.map((lent) => (
                  <a
                    key={lent.repo}
                    class="lent"
                    href={within(lent.repo, "/machines")}
                    onClick={(event) => {
                      event.preventDefault();
                      go(within(lent.repo, "/machines"));
                    }}
                  >
                    {short(lent.repo)}
                    {!isReady(lent) && <i>{readiness(machine, lent)}</i>}
                  </a>
                ))}
              </dd>
              <dt>同时做几张</dt>
              <dd>{slotsText(machine.tuning)}</dd>
              <dt>默认模型</dt>
              <dd>{modelText(machine.tuning.model) ?? "跟着 Cindy 的默认"}</dd>
              <dt>插件版本</dt>
              <dd>{machine.version ?? "还不知道"}</dd>
            </dl>
          </div>
        </section>
      ))}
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

interface GuideProps {
  readonly close: () => void;
}

function HowTo() {
  return (
    <>
      <ol class="guide">
        <li>装好 Git 和 Cindy，登录要用的模型。</li>
        <li>在 Cindy 的插件页点「添加插件」，选「从 GitHub Release 安装」，粘贴插件的地址。</li>
        <li>打开插件的设置，填工厂的地址，点「连接」。</li>
        <li>它会显示一个短号，和这一页上冒出来的一样，就点「同意」。</li>
      </ol>
      <Copy label="插件的地址" text={PLUGIN} />
      <Copy label="工厂的地址" text={location.host} />
    </>
  );
}

function Guide({ close }: GuideProps) {
  return (
    <Dialog title="加一台机器" onClose={close}>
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

interface KnocksProps {
  readonly api: Api;
  readonly names: readonly string[];
  readonly knocking: (any: boolean) => void;
  readonly refresh: () => void;
}

function Knocks({ api, names, knocking, refresh }: KnocksProps) {
  const [waiting, setWaiting] = useState<readonly KnockView[]>([]);
  const [chosen, setChosen] = useState<string>();
  const [problem, setProblem] = useState("");
  useEffect(() => {
    let gone = false;
    const look = async (): Promise<void> => {
      const answer = await api.knocks();
      if (!gone && answer.kind === "ok") setWaiting(answer.value);
    };
    void look();
    const timer = setInterval(() => void look(), LOOK_AGAIN_MS);
    return () => {
      gone = true;
      clearInterval(timer);
    };
  }, [api]);
  useEffect(() => {
    knocking(waiting.length > 0);
  }, [waiting.length]);
  const drop = (number: string): void => {
    setWaiting((all) => all.filter((one) => one.number !== number));
  };
  return (
    <>
      {problem !== "" && <p class="problem">{problem}</p>}
      {waiting.map(({ number }) => (
        <section key={number} class="machine knock">
          <header>
            <span class="lamp held" />
            <h2>{number}</h2>
            <span class="standing">那台电脑的插件设置里也是这个号，就点同意</span>
            <div class="doings">
              <Small
                onClick={() =>
                  void api.turnAway(number).then((answer) => {
                    if (answer.kind === "ok") drop(number);
                    else setProblem(why(answer));
                  })
                }
              >
                不要
              </Small>
              <Big
                onClick={() => {
                  setProblem("");
                  setChosen(number);
                }}
              >
                同意
              </Big>
            </div>
          </header>
        </section>
      ))}
      {chosen !== undefined && (
        <Admit
          api={api}
          number={chosen}
          usual={freeName(names)}
          done={() => {
            drop(chosen);
            refresh();
          }}
          close={() => {
            setChosen(undefined);
          }}
        />
      )}
    </>
  );
}

interface AdmitProps {
  readonly api: Api;
  readonly number: string;
  readonly usual: string;
  readonly done: () => void;
  readonly close: () => void;
}

function Admit({ api, number, usual, done, close }: AdmitProps) {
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
    <Dialog title={`同意 ${number} 接进来`} onClose={close}>
      <Field
        name="给它起个名字"
        flaw={problem === "" ? undefined : problem}
        hint="可以改，用小写字母、数字和连字符。重装过的电脑填它原来的名字，设置都还在"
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
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        <Big disabled={busy || name.trim() === ""} onClick={() => void send()}>
          {busy ? "正在接" : "同意接入"}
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
      <p class="hint">改了马上生效，不用保存。</p>
      <Field name="同时做几张" hint="不限就是有活马上做。这台电脑忙不过来，再设上限，多的会排队">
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
      <Field name="默认模型" hint="步骤和项目都没选模型时，用它">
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
      {tuning.full_access != null && (
        <Field
          name="完全访问"
          hint="仅对分配给这台机器的项目生效。允许后，项目管理员可让新会话使用这台电脑的本机权限。关闭不会中断已启动的会话。"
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
      <p>它的密钥马上失效，它不会再接活。交到它手上还没做完的订单，会换一台机器、开新会话接着做。</p>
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
