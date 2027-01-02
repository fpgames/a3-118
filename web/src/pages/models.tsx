import type { ComponentChildren } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { Catalog, Favorite, ListedModel, MachineView, Model } from "../generated/protocol.ts";
import { effortName } from "../model/factory.ts";
import {
  ALL,
  LIKED,
  RECENT,
  begin,
  current,
  items,
  modelOf,
  rails,
  sections,
  settle,
  versionOf,
  type Choice,
  type Item,
} from "../model/shelf.ts";
import { Big, Small } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Field, Segments } from "../parts/field.tsx";
import { Select } from "../parts/menu.tsx";

interface ModelsProps {
  readonly project?: boolean;
  readonly api: Api;
  readonly machines: readonly MachineView[];
  readonly machine: string;
  readonly chosen: Model | null | undefined;
  readonly without: string;
  readonly choose: (model: Model | undefined, version?: ListedModel) => Promise<string | undefined>;
  readonly close: () => void;
}

const BORROWED = "这个来源不是那台电脑自己的，常会弹卡片问你。弹了订单会显示「等你批准」，点掉就接着做。";
const TITLE = "选模型";
const SPEEDS = { off: "关", on: "开", ultra: "最快" } as const;

export function Models({
  api,
  project = false,
  machines,
  machine,
  chosen,
  without,
  choose,
  close,
}: ModelsProps) {
  const [at, setAt] = useState(machine);
  const [catalog, setCatalog] = useState<Catalog>();
  const [problem, setProblem] = useState("");
  const [round, setRound] = useState(0);
  useEffect(() => {
    let left = false;
    setCatalog(undefined);
    setProblem("");
    const list = project ? api.projectModels : api.models;
    void list(at).then((answer) => {
      if (left) return;
      if (answer.kind === "ok") setCatalog(answer.value);
      else setProblem(why(answer));
    });
    return () => {
      left = true;
    };
  }, [api, at, round, project]);
  const from = machines.length > 1 && (
    <Field name="看哪台机器的">
      <Select
        label="机器"
        options={machines.map((one) => ({ id: one.machine, name: one.machine }))}
        chosen={at}
        choose={setAt}
      />
    </Field>
  );
  if (catalog)
    return (
      <Shelf catalog={catalog} chosen={chosen} without={without} choose={choose} close={close}>
        {from}
      </Shelf>
    );
  return (
    <Dialog title={TITLE} size="wide" onClose={close}>
      {from}
      {problem === "" && <p class="empty">正在问 {at} 有哪些模型…</p>}
      {problem !== "" && (
        <div class="empty">
          <p class="problem">{problem}</p>
          <Small
            onClick={() => {
              setRound(round + 1);
            }}
          >
            再试一次
          </Small>
        </div>
      )}
    </Dialog>
  );
}

interface ShelfProps extends Pick<ModelsProps, "chosen" | "without" | "choose" | "close"> {
  readonly catalog: Catalog;
  readonly children: ComponentChildren;
}

function Shelf({ catalog, chosen, without, choose, close, children }: ShelfProps) {
  const all = items(catalog);
  const [tab, setTab] = useState(ALL);
  const [search, setSearch] = useState("");
  const [choice, setChoice] = useState<Choice | undefined>(() => current(all, chosen));
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "center" });
  }, []);
  const found = sections(catalog, all, tab, search);
  const liked = (item: Item): Favorite | undefined => {
    const from = tab === LIKED ? catalog.favorites : tab === RECENT ? catalog.recents : undefined;
    return from?.find(({ model, provider }) =>
      item.engines.some((one) => one.id === model && one.provider === provider),
    );
  };
  const finish = async (model: Model | undefined): Promise<void> => {
    setBusy(true);
    const refused = await choose(model, model && choice ? versionOf(choice) : undefined);
    setBusy(false);
    if (refused === undefined) close();
    else setProblem(refused);
  };
  return (
    <Dialog
      title={TITLE}
      size="wide"
      onClose={close}
      aside={
        chosen && (
          <p class="quiet">
            <button type="button" disabled={busy} onClick={() => void finish(undefined)}>
              {without}
            </button>
          </p>
        )
      }
      act={
        <Big disabled={!choice || busy} onClick={() => void finish(choice && modelOf(choice))}>
          {busy ? "正在记" : "就用这个"}
        </Big>
      }
    >
      {children}
      <div class="shelf">
        <nav aria-label="从哪里挑">
          {rails(catalog, all).map((rail) => (
            <div key={rail.title}>
              {rail.title !== "" && <p>{rail.title}</p>}
              {rail.tabs.map(({ key, name, count }) => (
                <button
                  key={key}
                  type="button"
                  aria-current={key === tab}
                  onClick={() => {
                    setTab(key);
                    list.current?.scrollTo(0, 0);
                  }}
                >
                  <span>{name}</span>
                  <i>{count}</i>
                </button>
              ))}
            </div>
          ))}
        </nav>
        <div class="found">
          <input
            type="search"
            placeholder="搜模型或供应商"
            aria-label="搜模型或供应商"
            value={search}
            onInput={(event) => {
              setSearch(event.currentTarget.value);
            }}
          />
          <div ref={list} role="listbox" aria-label="模型">
            {found.length === 0 && <p class="empty">没有找到</p>}
            {found.map((section) => (
              <section key={section.key}>
                {section.title !== "" && <h3>{section.title}</h3>}
                {section.problem !== undefined && <p class="hint">{section.problem}</p>}
                {section.items.map((item) => (
                  <button
                    key={item.key}
                    type="button"
                    role="option"
                    aria-selected={item.key === choice?.item.key}
                    onClick={() => {
                      setChoice(begin(item, liked(item)));
                    }}
                  >
                    <b>{item.name}</b>
                    <small>
                      {[...new Set(item.engines.map((one) => one.engine_name))].join(" · ")}
                      {tab === ALL || section.title !== "" ? "" : `，${item.source}`}
                    </small>
                  </button>
                ))}
              </section>
            ))}
          </div>
        </div>
        <aside>
          {choice && <Tune choice={choice} change={setChoice} />}
          {problem !== "" && <p class="problem">{problem}</p>}
        </aside>
      </div>
    </Dialog>
  );
}

function Tune({ choice, change }: { readonly choice: Choice; readonly change: (choice: Choice) => void }) {
  const { item, engine, effort, fast } = choice;
  const version = versionOf(choice);
  const engines = item.engines.map((one) => ({ id: one.engine, name: one.engine_name }));
  const efforts = (version?.efforts ?? []).map(({ id, name }) => ({ id, name: effortName(id, name) }));
  const speeds = (["off", ...(version?.speeds ?? [])] as const).map((id) => ({ id, name: SPEEDS[id] }));
  const set = (more: Partial<Choice>): void => {
    change(settle({ ...choice, ...more }));
  };
  return (
    <div class="tune">
      <h3>{item.name}</h3>
      <p class="hint">
        {item.source}
        {item.about !== "" && ` · ${item.about}`}
      </p>
      {item.place.kind !== "own" && <p class="problem">{BORROWED}</p>}
      <Field name="引擎">
        <Segments
          label="引擎"
          options={engines}
          chosen={engine}
          choose={(id) => {
            set({ engine: id });
          }}
        />
      </Field>
      {efforts.length > 0 && (
        <Field name="推理强度">
          <Segments
            label="推理强度"
            options={efforts}
            chosen={effort}
            choose={(id) => {
              set({ effort: id });
            }}
          />
        </Field>
      )}
      {speeds.length > 1 && (
        <Field name="Fast">
          <Segments
            label="Fast"
            options={speeds}
            chosen={fast}
            choose={(id) => {
              set({ fast: id });
            }}
          />
        </Field>
      )}
    </div>
  );
}
