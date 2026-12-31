import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type {
  FileKind,
  MachineView,
  Model,
  PipelineView,
  Proposal,
  StepView,
  Workshop,
} from "../generated/protocol.ts";
import {
  MOST_BACK,
  addStep,
  backTargets,
  blank,
  changeStep,
  changedSkills,
  copyOf,
  draftOf,
  flaws,
  isChanged,
  modelText,
  moveStep,
  proposalText,
  removeStep,
  sharedBy,
  type Draft,
  type Flaw,
} from "../model/factory.ts";
import { about } from "../model/order.ts";
import { lookable } from "../model/shelf.ts";
import { Big, Small } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Count, Field, Segments } from "../parts/field.tsx";
import { useHere } from "../parts/here.ts";
import { go } from "../parts/hooks.ts";
import { Select } from "../parts/menu.tsx";
import { SessionSettings } from "./sessions.tsx";
import { ReviewSettings } from "./review.tsx";
import { Models } from "./models.tsx";

const KINDS: readonly (readonly [FileKind, string])[] = [
  ["image", "图片"],
  ["video", "视频"],
  ["model", "模型文件"],
  ["document", "文档"],
  ["code", "代码"],
];
const DOERS = [
  { id: "main", name: "主会话" },
  { id: "team", name: "协同会话" },
  { id: "human", name: "停下来等我看" },
] as const;
const NONE = "";
const FRESH = "+";

interface PipelinesProps {
  readonly api: Api;
  readonly admin: boolean;
  readonly workshop: Workshop;
  readonly machines: readonly MachineView[];
  readonly chosen: string;
  readonly refresh: () => Promise<void>;
}

export function Pipelines(props: PipelinesProps) {
  const here = useHere();
  const { api, admin, workshop, machines, chosen, refresh } = props;
  const { pipelines } = workshop;
  const [fresh, setFresh] = useState<Draft>();
  const [drafts, setDrafts] = useState<Readonly<Record<string, Draft>>>({});
  const saved = pipelines.find((one) => one.id === chosen) ?? (fresh ? undefined : pipelines[0]);
  const base = saved ? draftOf(saved) : fresh;
  const id = base?.pipeline.id ?? "";
  const draft = drafts[id] ?? base;
  const put = (next: Draft | undefined): void => {
    const rest = Object.entries(drafts).filter(([known]) => known !== id);
    setDrafts(Object.fromEntries(next ? [...rest, [id, next]] : rest));
  };
  const start = (made: Draft): void => {
    setFresh(made);
    go(here(`/pipelines/${made.pipeline.id}`));
  };
  const settled = async (): Promise<void> => {
    put(undefined);
    setFresh(undefined);
    await refresh();
  };
  const listed = fresh && !pipelines.some((one) => one.id === fresh.pipeline.id) ? [fresh.pipeline] : [];
  return (
    <main>
      <div class="head">
        <h1>流水线</h1>
        <p>流水线保存在项目仓库，会话和评审设置保存在工厂。新订单按生效后的设置执行。</p>
        {admin && (
          <div class="doings">
            {workshop.sessions && (
              <SessionSettings api={api} machines={machines} saved={workshop.sessions} refresh={refresh} />
            )}
            {workshop.review && <ReviewSettings api={api} saved={workshop.review} refresh={refresh} />}
            <Small
              onClick={() => {
                start(blank());
              }}
            >
              新建一条
            </Small>
          </div>
        )}
      </div>
      {!admin && <p class="hint">只有仓库的管理员能改，你可以看。</p>}
      {workshop.proposal && (
        <Waiting api={api} admin={admin} proposal={workshop.proposal} settled={settled} />
      )}
      <div class="workshop">
        <nav class="pipes" aria-label="流水线">
          {[...listed, ...pipelines].map((one) => {
            const { name, steps } = drafts[one.id]?.pipeline ?? one;
            return (
              <button
                key={one.id}
                type="button"
                aria-current={one.id === id}
                onClick={() => {
                  go(here(`/pipelines/${one.id}`));
                }}
              >
                <b>{name || "还没起名"}</b>
                <small>{steps.map((step) => step.name || "没起名").join(" → ")}</small>
                {(drafts[one.id] ?? listed.includes(one)) && <em>没保存</em>}
              </button>
            );
          })}
        </nav>
        {draft && (
          <Bench
            key={id}
            api={api}
            admin={admin}
            workshop={workshop}
            machines={machines}
            saved={saved}
            draft={draft}
            put={put}
            copy={() => {
              start(copyOf(draft.pipeline));
            }}
            settled={settled}
            refresh={refresh}
          />
        )}
      </div>
    </main>
  );
}

interface WaitingProps {
  readonly api: Api;
  readonly admin: boolean;
  readonly proposal: Proposal;
  readonly settled: () => Promise<void>;
}

function Waiting({ api, admin, proposal, settled }: WaitingProps) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const send = async (call: Api["accept"]): Promise<void> => {
    setBusy(true);
    setProblem("");
    const answer = await call(proposal.number);
    if (answer.kind === "ok") await settled();
    else setProblem(why(answer));
    setBusy(false);
  };
  return (
    <section class="banner">
      <div>
        <h2>{proposalText(proposal)}</h2>
        <p>{problem === "" ? "生效前新订单还走原来的。" : problem}</p>
      </div>
      <div class="doings">
        <a class="small" href={proposal.url} target="_blank" rel="noreferrer">
          去 GitHub 看
        </a>
        {admin && (
          <>
            <Small disabled={busy} onClick={() => void send(api.withdraw)}>
              不要了
            </Small>
            <Big disabled={busy} onClick={() => void send(api.accept)}>
              {busy ? "正在处理" : "马上生效"}
            </Big>
          </>
        )}
      </div>
    </section>
  );
}

interface BenchProps {
  readonly api: Api;
  readonly admin: boolean;
  readonly workshop: Workshop;
  readonly machines: readonly MachineView[];
  readonly saved: PipelineView | undefined;
  readonly draft: Draft;
  readonly put: (draft: Draft | undefined) => void;
  readonly copy: () => void;
  readonly settled: () => Promise<void>;
  readonly refresh: () => Promise<void>;
}

function Bench(props: BenchProps) {
  const { api, admin, workshop, machines, saved, draft, put, copy, settled, refresh } = props;
  const { pipeline } = draft;
  const [at, setAt] = useState(pipeline.steps[0]?.id ?? "");
  const [dragged, setDragged] = useState<number>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [dropping, setDropping] = useState(false);
  const index = Math.max(
    0,
    pipeline.steps.findIndex((step) => step.id === at),
  );
  const step = pipeline.steps[index];
  const changed = isChanged(draft, saved, workshop.skills);
  const wrong = flaws(draft, workshop.skills);
  const waiting = workshop.proposal !== undefined && workshop.proposal !== null;
  const change = (more: Partial<PipelineView>): void => {
    put({ ...draft, pipeline: { ...pipeline, ...more } });
  };
  const flawOf = (field: Flaw["field"], of?: number): string | undefined =>
    changed ? wrong.find((flaw) => flaw.field === field && flaw.step === of)?.text : undefined;
  const [first] = changed ? wrong : [];
  const bad = problem !== "" || first !== undefined;
  const state = !changed ? "" : waiting ? "先处理上面那份没生效的改动，才能保存这一份" : "有改动还没保存";
  const said = problem === "" ? (first?.text ?? state) : problem;
  const save = async (): Promise<void> => {
    setBusy(true);
    setProblem("");
    const skills = [...changedSkills(draft, workshop.skills)];
    const commit = workshop.commit ?? null;
    const answer = await api.save({ commit, pipeline, skills });
    if (answer.kind === "ok") await settled();
    else setProblem(why(answer));
    setBusy(false);
  };
  return (
    <section class="bench">
      <div class="bench-top">
        <Field name="流水线叫什么" flaw={flawOf("pipeline")}>
          <input
            type="text"
            aria-label="流水线叫什么"
            maxLength={60}
            disabled={!admin}
            value={pipeline.name}
            onInput={(event) => {
              change({ name: event.currentTarget.value });
            }}
          />
        </Field>
        <Field name="什么时候用它">
          <input
            type="text"
            aria-label="什么时候用它"
            maxLength={200}
            disabled={!admin}
            placeholder="下单时会看到这句话"
            value={pipeline.when}
            onInput={(event) => {
              change({ when: event.currentTarget.value });
            }}
          />
        </Field>
        <Field name="同一步最多退回几次">
          <Count
            label="同一步最多退回几次"
            value={pipeline.max_back}
            from={0}
            to={MOST_BACK}
            disabled={!admin}
            change={(max_back) => {
              change({ max_back });
            }}
          />
        </Field>
      </div>
      <ol class="steps">
        {pipeline.steps.map((one, place) => (
          <li
            key={one.id}
            draggable={admin}
            class={dragged === place ? "dragged" : ""}
            onDragStart={() => {
              setDragged(place);
            }}
            onDragOver={(event) => {
              event.preventDefault();
            }}
            onDrop={(event) => {
              event.preventDefault();
              if (dragged !== undefined) put(moveStep(draft, dragged, place));
              setDragged(undefined);
            }}
            onDragEnd={() => {
              setDragged(undefined);
            }}
          >
            <button
              type="button"
              aria-current={one.id === step?.id}
              class={changed && wrong.some((flaw) => flaw.step === place) ? "wrong" : ""}
              onClick={() => {
                setAt(one.id);
              }}
            >
              <i>{place + 1}</i>
              <span>
                <b>{one.name || "还没起名"}</b>
                <small>{about(one)}</small>
              </span>
            </button>
          </li>
        ))}
        {admin && (
          <li class="more">
            <button
              type="button"
              onClick={() => {
                const next = addStep(draft);
                put(next);
                setAt(next.pipeline.steps.at(-1)?.id ?? at);
              }}
            >
              + 加一步
            </button>
          </li>
        )}
      </ol>
      {step && (
        <StepForm
          key={step.id}
          api={api}
          admin={admin}
          workshop={workshop}
          machines={machines}
          draft={draft}
          index={index}
          step={step}
          flawOf={(field) => flawOf(field, index)}
          put={put}
          select={setAt}
          refresh={refresh}
        />
      )}
      {admin && (
        <footer>
          <p class={bad ? "problem" : ""}>{said}</p>
          {!changed && (
            <>
              <Small onClick={copy}>复制一条</Small>
              <Small
                danger
                disabled={waiting}
                onClick={() => {
                  setDropping(true);
                }}
              >
                删掉这条
              </Small>
            </>
          )}
          {changed && (
            <>
              <Small
                disabled={busy}
                onClick={() => {
                  if (saved) put(undefined);
                  else void settled();
                }}
              >
                不改了
              </Small>
              <Big disabled={busy || waiting || wrong.length > 0} onClick={() => void save()}>
                {busy ? "正在保存" : "保存"}
              </Big>
            </>
          )}
        </footer>
      )}
      {dropping && (
        <Drop
          api={api}
          pipeline={pipeline}
          running={workshop.running.find((one) => one.pipeline === pipeline.id)?.orders ?? 0}
          settled={settled}
          close={() => {
            setDropping(false);
          }}
        />
      )}
    </section>
  );
}

interface DropProps {
  readonly api: Api;
  readonly pipeline: PipelineView;
  readonly running: number;
  readonly settled: () => Promise<void>;
  readonly close: () => void;
}

function Drop({ api, pipeline, running, settled, close }: DropProps) {
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const send = async (): Promise<void> => {
    setBusy(true);
    const answer = await api.drop(pipeline.id);
    setBusy(false);
    if (answer.kind !== "ok") {
      setProblem(why(answer));
      return;
    }
    close();
    await settled();
  };
  return (
    <Dialog title={`删掉「${pipeline.name}」`} danger onClose={close}>
      <p>
        {running > 0
          ? `现在有 ${running} 张订单在走这条流水线。它们会照原来的做完，新订单不能再选它。`
          : "现在没有订单在走它。删掉后，新订单不能再选它。"}
      </p>
      <p class="hint">删掉也要点一次「马上生效」。用到的 Skill 都留着。</p>
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        <Big tone="danger" disabled={busy} onClick={() => void send()}>
          {busy ? "正在删" : "删掉"}
        </Big>
      </div>
    </Dialog>
  );
}

interface StepFormProps {
  readonly api: Api;
  readonly admin: boolean;
  readonly workshop: Workshop;
  readonly machines: readonly MachineView[];
  readonly draft: Draft;
  readonly index: number;
  readonly step: StepView;
  readonly flawOf: (field: Flaw["field"]) => string | undefined;
  readonly put: (draft: Draft) => void;
  readonly select: (step: string) => void;
  readonly refresh: () => Promise<void>;
}

function StepForm(props: StepFormProps) {
  const { api, admin, workshop, machines, draft, index, step, flawOf, put, select, refresh } = props;
  const { pipeline } = draft;
  const change = (more: Partial<StepView>): void => {
    put(changeStep(draft, index, more));
  };
  const doer = step.human ? "human" : step.team ? "team" : "main";
  const targets = backTargets(pipeline, index);
  const lost = typeof step.back === "string" && !targets.some(({ id }) => id === step.back);
  const backs = [
    { id: NONE, name: step.human ? "由我当场选" : "不退回，停下来等我处理" },
    ...targets.map(({ id, name }) => ({ id, name: name || "还没起名" })),
    ...(lost ? [{ id: step.back ?? "", name: "已经不能退回到那一步了" }] : []),
  ];
  return (
    <div class="step">
      <div>
        <Field name="这一步叫什么" flaw={flawOf("name")}>
          <input
            type="text"
            aria-label="这一步叫什么"
            maxLength={60}
            disabled={!admin}
            value={step.name}
            onInput={(event) => {
              change({ name: event.currentTarget.value });
            }}
          />
        </Field>
        <Field name="谁来做" flaw={flawOf("place")}>
          <Segments
            label="谁来做"
            options={DOERS}
            chosen={doer}
            disabled={!admin}
            choose={(id) => {
              change({ human: id === "human", team: id === "team" });
            }}
          />
        </Field>
        {(targets.length > 0 || lost) && (
          <Field name="没通过退回到" flaw={flawOf("back")}>
            <Select
              label="没通过退回到"
              options={backs}
              chosen={step.back ?? NONE}
              disabled={!admin}
              choose={(back) => {
                change({ back: back === NONE ? undefined : back });
              }}
            />
          </Field>
        )}
        {!step.human && (
          <Field name="必须交什么" flaw={flawOf("output")}>
            <div class="checks">
              {KINDS.map(([kind, name]) => (
                <label key={kind}>
                  <input
                    type="checkbox"
                    disabled={!admin}
                    checked={step.output?.includes(kind) === true}
                    onChange={() => {
                      const had = step.output ?? [];
                      const next = had.includes(kind) ? had.filter((one) => one !== kind) : [...had, kind];
                      const inOrder = KINDS.map(([one]) => one).filter((one) => next.includes(one));
                      change({ output: inOrder.length > 0 ? inOrder : undefined });
                    }}
                  />
                  {name}
                </label>
              ))}
            </div>
          </Field>
        )}
        {!step.human && (
          <ModelField
            api={api}
            admin={admin}
            machines={machines}
            pipeline={pipeline.id}
            step={step.id}
            chosen={workshop.chosen}
            refresh={refresh}
          />
        )}
        {admin && (
          <div class="moves">
            <Small
              disabled={index === 0}
              onClick={() => {
                put(moveStep(draft, index, index - 1));
              }}
            >
              往前移
            </Small>
            <Small
              disabled={index === pipeline.steps.length - 1}
              onClick={() => {
                put(moveStep(draft, index, index + 1));
              }}
            >
              往后移
            </Small>
            <Small
              danger
              disabled={pipeline.steps.length === 1}
              onClick={() => {
                put(removeStep(draft, index));
                select(pipeline.steps[index - 1]?.id ?? pipeline.steps[index + 1]?.id ?? "");
              }}
            >
              删掉这一步
            </Small>
          </div>
        )}
      </div>
      {step.human ? (
        <p class="hint">走到这一步，订单会停下来，在看板上标黄等你。你看过前面交的东西，满意就往下走。</p>
      ) : (
        <SkillField {...props} change={change} />
      )}
    </div>
  );
}

interface ModelFieldProps {
  readonly api: Api;
  readonly admin: boolean;
  readonly machines: readonly MachineView[];
  readonly pipeline: string;
  readonly step: string;
  readonly chosen: Workshop["chosen"];
  readonly refresh: () => Promise<void>;
}

function ModelField({ api, admin, machines, pipeline, step, chosen, refresh }: ModelFieldProps) {
  const [open, setOpen] = useState(false);
  const known = chosen.find((one) => one.pipeline === pipeline && one.step === step)?.model;
  const online = lookable(machines);
  const choose = async (model: Model | undefined): Promise<string | undefined> => {
    const answer = await api.choose({ pipeline, step, model: model ?? null });
    if (answer.kind !== "ok") return why(answer);
    await refresh();
    return undefined;
  };
  const hint = online.length === 0 ? "没有机器在线，看不到有哪些模型" : "选了马上生效，不用保存";
  return (
    <Field name="用什么模型" hint={admin ? hint : undefined}>
      <button
        type="button"
        class="picked"
        disabled={!admin || online.length === 0}
        onClick={() => {
          setOpen(true);
        }}
      >
        <b>{modelText(known) ?? "跟着开发会话的设置"}</b>
        <small>{known?.source ?? ""}</small>
      </button>
      {open && (
        <Models
          project
          api={api}
          machines={online}
          machine={online[0]?.machine ?? ""}
          chosen={known}
          without="跟着开发会话的设置"
          choose={choose}
          close={() => {
            setOpen(false);
          }}
        />
      )}
    </Field>
  );
}

interface SkillFieldProps extends StepFormProps {
  readonly change: (more: Partial<StepView>) => void;
}

function SkillField({ api, admin, workshop, draft, step, flawOf, put, change }: SkillFieldProps) {
  const [others, setOthers] = useState<readonly string[]>([]);
  const [problem, setProblem] = useState("");
  const name = step.skill ?? undefined;
  const saved = workshop.skills.find((skill) => skill.name === name)?.text;
  const text = name === undefined ? "" : (draft.skills[name] ?? saved ?? "");
  const known = new Set([...workshop.skills.map((skill) => skill.name), ...others]);
  const own = name !== undefined && !known.has(name);
  useEffect(() => {
    if (!admin) return;
    void api.skills().then((answer) => {
      if (answer.kind === "ok") setOthers(answer.value);
    });
  }, [admin]);
  const write = (skill: string, words: string): Draft => ({
    ...draft,
    skills: { ...draft.skills, [skill]: words },
  });
  const pick = async (id: string): Promise<void> => {
    setProblem("");
    if (id === NONE) {
      change({ skill: undefined });
      return;
    }
    const skill = id === FRESH ? `${step.id}-how` : id;
    const place = draft.pipeline.steps.findIndex((one) => one.id === step.id);
    if (id !== FRESH && workshop.skills.some((one) => one.name === id)) {
      change({ skill });
      return;
    }
    const found = id === FRESH ? undefined : await api.skill(id);
    if (found && found.kind !== "ok") {
      setProblem(why(found));
      return;
    }
    put(changeStep(write(skill, found?.value.text ?? ""), place, { skill }));
  };
  const rename = (next: string): void => {
    if (name === undefined) return;
    const { [name]: words = "", ...rest } = draft.skills;
    const place = draft.pipeline.steps.findIndex((one) => one.id === step.id);
    put(changeStep({ ...draft, skills: { ...rest, [next]: words } }, place, { skill: next }));
  };
  const shared = name === undefined ? [] : sharedBy(name, workshop.pipelines, draft, step.id);
  const options = [
    { id: NONE, name: "不用 Skill", about: "照订单从头做到尾" },
    ...[...known].toSorted().map((id) => ({ id, name: id })),
    ...(own ? [{ id: name, name: `${name}（新的）` }] : []),
    { id: FRESH, name: "新写一个" },
  ];
  return (
    <div class="how">
      <Field name="怎么做" flaw={flawOf("skill") ?? (problem === "" ? undefined : problem)}>
        <Select
          label="用哪个 Skill"
          options={options}
          chosen={name ?? NONE}
          disabled={!admin}
          choose={(id) => void pick(id)}
        />
        {own && (
          <input
            type="text"
            aria-label="Skill 的名字"
            spellcheck={false}
            maxLength={32}
            value={name}
            onChange={(event) => {
              rename(event.currentTarget.value.trim().toLowerCase());
            }}
          />
        )}
        {name !== undefined && (
          <textarea
            aria-label="Skill 的内容"
            rows={14}
            disabled={!admin}
            placeholder="写清楚怎么做、做到什么程度、不能做什么"
            value={text}
            onInput={(event) => {
              put(write(name, event.currentTarget.value));
            }}
          />
        )}
      </Field>
      {shared.length > 0 && <p class="hint">{shared.join("、")}也用它，改了会一起变。</p>}
    </div>
  );
}
