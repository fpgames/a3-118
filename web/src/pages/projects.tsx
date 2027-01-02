import { useEffect, useState } from "preact/hooks";
import { createApi, why, type Api } from "../api/api.ts";
import type { Choices, MachineView, Me, Preview, ProjectView } from "../generated/protocol.ts";
import { STARTER, busyness, giving, inOrder, owner, shelves, short } from "../model/project.ts";
import { begin } from "../model/steps.ts";
import { Big, Small } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { GitHubMark } from "../parts/github.tsx";
import { within } from "../parts/here.ts";
import { go } from "../parts/hooks.ts";
import { Tick } from "../parts/tick.tsx";
import { Begin } from "./begin.tsx";

interface ProjectsProps {
  readonly api: Api;
  readonly machines: readonly MachineView[] | undefined;
  readonly opening: boolean;
  readonly send: typeof fetch;
  readonly me: Me;
  readonly projects: readonly ProjectView[];
  readonly refresh: () => Promise<void>;
}

const follow =
  (path: string) =>
  (event: Event): void => {
    event.preventDefault();
    go(path);
  };

export function Projects({ api, send, me, projects, machines, opening, refresh }: ProjectsProps) {
  const [adding, setAdding] = useState(opening);
  const fresh = me.owner && projects.length === 0 && machines ? begin(machines.length) : undefined;
  const asking = projects.reduce((sum, one) => sum + one.asking, 0);
  return (
    <main>
      <div class="head">
        <h1>项目</h1>
        <p>
          {projects.length} 个{asking > 0 && `，${asking} 张单在等人`}
        </p>
        {me.owner && fresh !== "project" && (
          <div class="doings">
            <Small
              onClick={() => {
                setAdding(true);
              }}
            >
              加一个项目
            </Small>
          </div>
        )}
      </div>
      {inOrder(projects).map((project) => (
        <Project key={project.repo} project={project} />
      ))}
      {projects.length === 0 && !me.owner && <p class="empty">工厂里还没有你能看的项目。</p>}
      {fresh === "machine" && (
        <Begin now={fresh} title="先接一台干活的电脑" hint="工厂把活派给装了 Cindy 的电脑做。">
          <Big
            onClick={() => {
              go("/machines");
            }}
          >
            去接电脑
          </Big>
        </Begin>
      )}
      {fresh === "project" && (
        <Begin now={fresh} title="加一个要做的项目">
          <Big
            onClick={() => {
              setAdding(true);
            }}
          >
            加一个项目
          </Big>
        </Begin>
      )}
      {adding && (
        <Add
          api={api}
          send={send}
          refresh={refresh}
          close={() => {
            setAdding(false);
            if (opening) go("/projects", true);
          }}
        />
      )}
    </main>
  );
}

function Project({ project }: { readonly project: ProjectView }) {
  const { repo, waiting, pipelines, machines, problem, asking } = project;
  const [board, order] = [within(repo, "/"), (number: number) => within(repo, `/o/${number}`)];
  const lamp = asking > 0 || typeof problem === "string" ? "held" : "";
  return (
    <section class="machine project">
      <a class="whole" href={board} onClick={follow(board)}>
        <header>
          <span class={`lamp ${lamp}`} />
          <h2>{short(repo)}</h2>
          <span class="standing">
            {owner(repo)}，{busyness(project)}
          </span>
        </header>
      </a>
      <div class="machine-body">
        <div>
          <h3>等人处理</h3>
          {waiting.length === 0 && <p class="hint">没有</p>}
          {waiting.map(({ order: number, title, step }) => (
            <a key={number} class="job" href={order(number)} onClick={follow(order(number))}>
              <span>#{number}</span>
              <b>{title}</b>
              <i>{step}</i>
            </a>
          ))}
        </div>
        <dl>
          <dt>流水线</dt>
          <dd class={typeof problem === "string" ? "problem" : ""}>{problem ?? pipelines.join("、")}</dd>
          <dt>机器</dt>
          <dd>{machines.length === 0 ? "还没有给它机器" : machines.join("、")}</dd>
          <dt>你是</dt>
          <dd>{project.admin ? "管理员" : "成员"}</dd>
        </dl>
      </div>
    </section>
  );
}

interface AddProps {
  readonly api: Api;
  readonly send: typeof fetch;
  readonly refresh: () => Promise<void>;
  readonly close: () => void;
}

function Add({ api, send, refresh, close }: AddProps) {
  const [choices, setChoices] = useState<Choices>();
  const [words, setWords] = useState("");
  const [repo, setRepo] = useState<string>();
  const [settling, setSettling] = useState(false);
  const [problem, setProblem] = useState("");
  const look = async (): Promise<void> => {
    const answer = await api.choices();
    if (answer.kind === "ok") setChoices(answer.value);
    else setProblem(why(answer));
  };
  useEffect(() => {
    void look();
    const again = (): void => void look();
    addEventListener("focus", again);
    document.addEventListener("visibilitychange", again);
    return () => {
      removeEventListener("focus", again);
      document.removeEventListener("visibilitychange", again);
    };
  }, [api]);
  if (settling && repo !== undefined)
    return (
      <Settle
        api={api}
        send={send}
        repo={repo}
        refresh={refresh}
        back={() => {
          setSettling(false);
        }}
        close={close}
      />
    );
  const found = shelves(choices?.projects ?? [], words);
  const page = choices?.more_url ?? undefined;
  const nowhere = choices?.projects.length === 0 && typeof choices.problem !== "string";
  if (nowhere && page !== undefined)
    return (
      <Dialog title="加一个项目" onClose={close}>
        <p>工厂的 GitHub App 还没装到你的任何仓库上。去 GitHub 上选好仓库，回来就能加。</p>
        <div class="dialog-foot">
          <p />
          <Big tone="secondary" onClick={close}>
            算了
          </Big>
          <Big onClick={() => window.open(page, "_blank", "noreferrer")}>
            <GitHubMark />
            去选仓库
          </Big>
        </div>
      </Dialog>
    );
  return (
    <Dialog title="加一个项目" onClose={close}>
      <p class="hint">第 1 步，共 2 步</p>
      <input
        type="search"
        aria-label="搜项目名"
        placeholder="搜项目名"
        value={words}
        onInput={(event) => {
          setWords(event.currentTarget.value);
        }}
      />
      {!choices && problem === "" && <p class="hint">正在问 GitHub 你有哪些项目…</p>}
      <div class="offers">
        {found.map(({ owner: name, choices: listed }) => (
          <div key={name} class="ticks" role="radiogroup" aria-label={name}>
            <h3>{name}</h3>
            {listed.map((choice) => (
              <Tick
                key={choice.repo}
                kind="radio"
                on={choice.repo === repo}
                disabled={choice.added}
                title={short(choice.repo)}
                about={choice.added ? "已经在工厂里" : choice.private ? "私有" : "公开"}
                press={() => {
                  setRepo(choice.repo);
                }}
              />
            ))}
          </div>
        ))}
        {choices && found.length === 0 && <p class="hint">没有找到</p>}
      </div>
      {typeof choices?.problem === "string" && (
        <p class="problem">
          {choices.problem}。<a href="/login">重新登录</a>
        </p>
      )}
      {page !== undefined && (
        <p class="hint">
          没看到想要的？
          <a href={page} target="_blank" rel="noreferrer">
            去 GitHub 上给工厂勾选
          </a>
          ，回来就能看到。
        </p>
      )}
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" onClick={close}>
          算了
        </Big>
        <Big
          disabled={repo === undefined}
          onClick={() => {
            setSettling(true);
          }}
        >
          下一步
        </Big>
      </div>
    </Dialog>
  );
}

interface SettleProps extends AddProps {
  readonly repo: string;
  readonly back: () => void;
}

function Settle({ api, send, repo, refresh, back, close }: SettleProps) {
  const [preview, setPreview] = useState<Preview>();
  const [machines, setMachines] = useState<readonly MachineView[]>([]);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = useState("");
  const [problem, setProblem] = useState("");
  useEffect(() => {
    void Promise.all([api.preview(repo), api.machines()]).then(([seen, crew]) => {
      if (seen.kind === "ok") setPreview(seen.value);
      else setProblem(why(seen));
      if (crew.kind !== "ok") return;
      setMachines(crew.value);
      setChosen(new Set(crew.value.filter(({ online }) => online).map(({ machine }) => machine)));
    });
  }, [api, repo]);
  const toggle = (machine: string): void => {
    const next = new Set(chosen);
    if (!next.delete(machine)) next.add(machine);
    setChosen(next);
  };
  const add = async (): Promise<void> => {
    setBusy("正在加");
    setProblem("");
    const added = await api.add(repo, giving(machines, repo, chosen));
    if (added.kind !== "ok") {
      setBusy("");
      setProblem(why(added));
      return;
    }
    if (preview?.ready_made === false) {
      setBusy("正在放流水线");
      await start(createApi(send, repo));
    }
    await refresh();
    close();
    go(within(repo, "/machines"));
  };
  const ready = preview?.ready_made === true;
  const names = preview?.pipelines.map(({ name }) => name).join("、") ?? "";
  return (
    <Dialog title={short(repo)} onClose={close}>
      <p class="hint">第 2 步，共 2 步</p>
      <div class="ticks">
        <h3>流水线</h3>
        {!preview && problem === "" && <p class="hint">正在看项目里有没有…</p>}
        {preview && typeof preview.problem === "string" && (
          <p class="problem">{preview.problem}。先加进来也行，改好之前下不了单。</p>
        )}
        {preview && typeof preview.problem !== "string" && (
          <p class="told">
            <b>{ready ? names : STARTER.name}</b>
            <small>
              {ready
                ? "项目里写好的，直接用"
                : `项目里还没有，先放一条：${STARTER.steps.map(({ name }) => name).join(" → ")}`}
            </small>
          </p>
        )}
      </div>
      <div class="ticks">
        <h3>给它用哪几台机器</h3>
        {machines.length === 0 && <p class="hint">还没有机器，加进来以后再接也行</p>}
        {machines.map(({ machine, online }) => (
          <Tick
            key={machine}
            kind="checkbox"
            on={chosen.has(machine)}
            title={machine}
            about={online ? "在线" : "不在线"}
            press={() => {
              toggle(machine);
            }}
          />
        ))}
      </div>
      <p class="hint">选中的机器会自己拉项目，再照项目写的装好、查齐，好了才接活。</p>
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="dialog-foot">
        <p />
        <Big tone="secondary" disabled={busy !== ""} onClick={back}>
          上一步
        </Big>
        <Big disabled={busy !== "" || !preview} onClick={() => void add()}>
          {busy === "" ? "加进来" : busy}
        </Big>
      </div>
    </Dialog>
  );
}

const TRIES = 20;
const PAUSE_MS = 1_000;

async function start(api: Api): Promise<void> {
  for (let count = 0; count < TRIES; count += 1) {
    const bench = await api.workshop();
    if (bench.kind === "ok" && typeof bench.value.commit === "string") {
      const saved = await api.save({ commit: bench.value.commit, pipeline: STARTER, skills: [] });
      if (saved.kind === "ok") await api.accept(saved.value.number);
      return;
    }
    await new Promise((done) => setTimeout(done, PAUSE_MS));
  }
}
