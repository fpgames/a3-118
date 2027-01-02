import type { ComponentChildren } from "preact";
import { useEffect, useMemo, useState } from "preact/hooks";
import { createApi, type Api } from "../api/api.ts";
import type { Inside, Live, View } from "../api/live.ts";
import type { InstallView, MachineView, Me, ProjectView, Workshop } from "../generated/protocol.ts";
import { choices, pipelines, repo } from "../model/order.ts";
import { busyness, inOrder, landing, owner, route, short } from "../model/project.ts";
import { Big } from "../parts/button.tsx";
import { Face } from "../parts/face.tsx";
import { GitHubMark } from "../parts/github.tsx";
import { InProject, useHere, within } from "../parts/here.ts";
import { go, usePath } from "../parts/hooks.ts";
import { IconButton } from "../parts/icon.tsx";
import { useKnocks } from "../parts/knocks.ts";
import { Menu } from "../parts/menu.tsx";
import { Picker } from "../parts/picker.tsx";
import { Stage } from "../parts/stage.tsx";
import { Begin } from "./begin.tsx";
import { Board } from "./board.tsx";
import { Detail } from "./detail.tsx";
import { Install, Started } from "./install.tsx";
import { Machines } from "./machines.tsx";
import { Pipelines } from "./pipelines.tsx";
import { Place } from "./place.tsx";
import { Projects } from "./projects.tsx";
import { Readiness } from "./readiness.tsx";
import { Settings } from "./settings.tsx";
import { Topology } from "./topology.tsx";

const WHY: Readonly<Record<string, string>> = {
  denied: "这个 GitHub 账号在工厂的项目里都没有写入权限。找项目的管理员加上，再登录一次。",
  again: "刚才没有登录成，再试一次。",
};

export interface Room {
  readonly api: Api;
  readonly live: Live;
}

interface AppProps {
  readonly send: typeof fetch;
  readonly open: (project: string) => Room;
}

interface Hall {
  readonly me: Me;
  readonly projects: readonly ProjectView[];
}

const LOOK_AGAIN_MS = 15_000;

export function App({ send, open }: AppProps) {
  const api = useMemo(() => createApi(send), [send]);
  const [hall, setHall] = useState<Hall | "outside">();
  const [install, setInstall] = useState<InstallView>();
  const [started, setStarted] = useState<string>();
  const path = usePath();
  const refresh = async (): Promise<void> => {
    const view = await api.install();
    if (view.kind === "ok" && view.value.step !== "done") {
      setInstall(view.value);
      return;
    }
    if (view.kind === "ok") setInstall(undefined);
    const [me, projects] = await Promise.all([api.me(), api.projects()]);
    if (me.kind === "outside" || projects.kind === "outside") setHall("outside");
    if (me.kind === "ok" && projects.kind === "ok") setHall({ me: me.value, projects: projects.value });
  };
  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), LOOK_AGAIN_MS);
    return () => {
      clearInterval(timer);
    };
  }, [api]);
  const inside = hall === "outside" ? undefined : hall;
  const next = inside && landing(path, inside.projects);
  useEffect(() => {
    if (next !== undefined) go(next, true);
  }, [next]);
  const { project, kind, id } = route(path);
  if (started !== undefined)
    return (
      <>
        <Stage />
        <Started api={api} code={started} />
      </>
    );
  if (install)
    return (
      <>
        <Stage />
        <Install api={api} view={install} refresh={refresh} />
      </>
    );
  return (
    <>
      <Stage />
      {hall === "outside" && <Door />}
      {hall === undefined && <p class="loading">正在打开工厂…</p>}
      {inside && project !== undefined && (
        <InProject value={project} key={project}>
          <Within send={send} hall={inside} project={project} open={open} refresh={refresh} />
        </InProject>
      )}
      {inside && project === undefined && next === undefined && (
        <Lobby
          api={api}
          send={send}
          hall={inside}
          kind={kind}
          adding={id === "add"}
          refresh={refresh}
          started={setStarted}
        />
      )}
    </>
  );
}

interface LobbyProps {
  readonly api: Api;
  readonly send: typeof fetch;
  readonly hall: Hall;
  readonly kind: string;
  readonly adding: boolean;
  readonly refresh: () => Promise<void>;
  readonly started: (code: string) => void;
}

function Lobby({ api, send, hall, kind, adding, refresh, started }: LobbyProps) {
  const { me, projects } = hall;
  const [machines, setMachines] = useState<readonly MachineView[]>();
  const onMachines = kind === "machines" && me.owner;
  const onTopology = kind === "topology" && me.owner;
  const onSettings = kind === "settings" && me.owner;
  const onProjects = !onMachines && !onTopology && !onSettings;
  const wanted = onMachines || (onProjects && me.owner && projects.length === 0);
  const knocks = useKnocks(api, onMachines);
  const look = async (): Promise<void> => {
    const answer = await api.machines();
    if (answer.kind === "ok") setMachines(answer.value);
  };
  useEffect(() => {
    if (!wanted) return undefined;
    void look();
    const timer = setInterval(() => void look(), LOOK_AGAIN_MS);
    return () => {
      clearInterval(timer);
    };
  }, [wanted]);
  const pages = [
    { path: "/projects", on: onProjects, name: "项目" },
    ...(me.owner
      ? [
          { path: "/machines", on: onMachines, name: "机器" },
          { path: "/topology", on: onTopology, name: "拓扑" },
          { path: "/settings", on: onSettings, name: "设置" },
        ]
      : []),
  ];
  return (
    <div class="wrap">
      <header class="top">
        <div class="brand">
          <HomeLink>
            <img src="/icon.png" alt="回首页" />
          </HomeLink>
          <div>
            <HomeLink>
              <Wordmark />
            </HomeLink>
            <span class="repo">全部项目</span>
          </div>
        </div>
        <Nav pages={pages} />
        <span class="gap" />
        <Who api={api} me={me} live={onTopology ? undefined : true} />
      </header>
      <Again me={me} />
      {onTopology && <Topology api={api} />}
      {onSettings && <Settings api={api} started={started} />}
      {onProjects && (
        <Projects
          api={api}
          send={send}
          me={me}
          projects={projects}
          machines={machines}
          opening={adding}
          refresh={refresh}
        />
      )}
      {onMachines && (
        <Machines
          api={api}
          machines={machines}
          knocks={knocks}
          idle={projects.length === 0}
          refresh={() => void look()}
        />
      )}
    </div>
  );
}

function Again({ me }: { readonly me: Me }) {
  if (me.known) return null;
  return (
    <section class="banner">
      <div>
        <h2>重新登录一次，GitHub 上才显示成你</h2>
        <p>不重新登录也能用，只是你下的单、提的意见会先显示成工厂。</p>
      </div>
      <a class="small" href="/login">
        重新登录
      </a>
    </section>
  );
}

interface InsideProps {
  readonly send: typeof fetch;
  readonly hall: Hall;
  readonly project: string;
  readonly open: (project: string) => Room;
  readonly refresh: () => Promise<void>;
}

function Within({ hall, project, open, refresh }: InsideProps) {
  const { api, live } = useMemo(() => open(project), [open, project]);
  const [view, setView] = useState<View>(live.view());
  useEffect(() => {
    const look = (): void => {
      setView(live.view());
    };
    const ignore = live.watch(look);
    void live.start();
    return () => {
      ignore();
      live.stop();
    };
  }, [live]);
  if (view.kind === "loading") return <p class="loading">正在打开 {project}…</p>;
  if (view.kind === "outside")
    return (
      <main class="door">
        <h1>{project}</h1>
        <p>你没有这个项目的权限，或者它不在工厂里。</p>
        <Big
          onClick={() => {
            go("/projects");
          }}
        >
          看我的项目
        </Big>
      </main>
    );
  return <Shopfloor api={api} live={live} view={view} hall={hall} project={project} refreshHall={refresh} />;
}

function Wordmark() {
  return (
    <span class="logo">
      A3<i>-</i>118
    </span>
  );
}

function HomeLink({ children }: { readonly children: ComponentChildren }) {
  return (
    <a
      class="home"
      href="/"
      onClick={(event) => {
        event.preventDefault();
        go("/");
      }}
    >
      {children}
    </a>
  );
}

function RepoLink({ url }: { readonly url: string }) {
  const found = repo(url);
  if (!found) return null;
  const { owner, name } = found;
  return (
    <a class="repo" href={url} target="_blank" rel="noreferrer" title={`在 GitHub 打开 ${owner}/${name}`}>
      <GitHubMark />
      <span>
        <i>{owner}/</i>
        {name}
      </span>
    </a>
  );
}

function Door() {
  const why = WHY[new URLSearchParams(location.search).get("login") ?? ""];
  return (
    <main class="door">
      <h1>
        <Wordmark />
      </h1>
      <p>一间 Agent 工厂。用 GitHub 账号登录，能写入工厂里任何一个项目的人都能进来。</p>
      {why !== undefined && <p class="problem">{why}</p>}
      <Big
        onClick={() => {
          location.assign("/login");
        }}
      >
        <GitHubMark />用 GitHub 登录
      </Big>
    </main>
  );
}

interface Page {
  readonly path: string;
  readonly on: boolean;
  readonly name: string;
}

function Nav({ pages }: { readonly pages: readonly Page[] }) {
  return (
    <nav class="pages" aria-label="工厂">
      {pages.map(({ path, on, name }) => (
        <a
          key={path}
          href={path}
          aria-current={on ? "page" : undefined}
          onClick={(event) => {
            event.preventDefault();
            go(path);
          }}
        >
          {name}
        </a>
      ))}
    </nav>
  );
}

interface WhoProps {
  readonly api: Api;
  readonly me: Me;
  readonly live: boolean | undefined;
}

function Who({ api, me, live }: WhoProps) {
  return (
    <span class="who">
      <span class="mine" title={me.login}>
        <Face login={me.login} />
        {live !== undefined && (
          <span
            class={`lamp ${live ? "" : "off"}`}
            role="img"
            aria-label={live ? "实时" : "断开了，正在重连"}
          />
        )}
      </span>
      <b>{me.login}</b>
      <IconButton
        kind="leave"
        label="退出登录"
        onClick={() =>
          void api.leave().then(() => {
            location.assign("/");
          })
        }
      />
    </span>
  );
}

interface SwitchProps {
  readonly projects: readonly ProjectView[];
  readonly project: string;
}

function Switch({ projects, project }: SwitchProps) {
  const options = inOrder(projects).map((one) => ({
    id: one.repo,
    view: (
      <>
        <span>
          <b>{short(one.repo)}</b>
          <small>
            {owner(one.repo)}，{busyness(one)}
          </small>
        </span>
        {one.asking > 0 && <em>{one.asking}</em>}
      </>
    ),
  }));
  return (
    <div class="switch">
      <Menu
        label="项目"
        spoken={`项目：${project}`}
        options={options}
        chosen={project}
        choose={(next) => {
          go(within(next, "/"));
        }}
      >
        <b>{short(project)}</b>
      </Menu>
    </div>
  );
}

interface Floor {
  readonly machines: readonly MachineView[] | undefined;
  readonly workshop: Workshop | undefined;
  readonly refresh: () => Promise<void>;
}

function useFloor(api: Api, view: Inside, wanted: boolean): Floor {
  const [machines, setMachines] = useState<readonly MachineView[]>();
  const [workshop, setWorkshop] = useState<Workshop>();
  const refresh = async (): Promise<void> => {
    const [crew, bench] = await Promise.all([api.machines(), api.workshop()]);
    if (crew.kind === "ok") setMachines(crew.value);
    if (bench.kind === "ok") setWorkshop(bench.value);
  };
  useEffect(() => {
    if (wanted) void refresh();
  }, [wanted, view.round, view.heard]);
  return { machines, workshop, refresh };
}

interface ShopfloorProps {
  readonly api: Api;
  readonly live: Live;
  readonly view: Inside;
  readonly hall: Hall;
  readonly project: string;
  readonly refreshHall: () => Promise<void>;
}

function Shopfloor({ api, live, view, hall, project, refreshHall }: ShopfloorProps) {
  const [path, orders] = [usePath(), [...view.orders.values()]];
  const [placing, setPlacing] = useState(false);
  const all = pipelines(view.shop.pipelines, orders);
  const { kind, id } = route(path);
  const here = useHere();
  const blocked = typeof view.shop.problem === "string" || view.shop.pipelines.length === 0;
  const first = kind !== "o" && kind !== "pipelines" && hall.me.owner && orders.length === 0 && !blocked;
  const manned = (hall.projects.find(({ repo }) => repo === project)?.machines.length ?? 0) > 0;
  const onFloor = kind === "machines" || kind === "pipelines";
  const { machines, workshop, refresh } = useFloor(api, view, onFloor);
  const order = kind === "o" ? view.orders.get(Number(id)) : undefined;
  const wanted = order?.pipeline.id ?? id;
  const current = all.find((pipeline) => pipeline.id === wanted) ?? all[0];
  return (
    <div class="wrap">
      <header class="top">
        <div class="brand">
          <HomeLink>
            <img src="/icon.png" alt="回首页" />
          </HomeLink>
          <div>
            <HomeLink>
              <Wordmark />
            </HomeLink>
            {hall.projects.length > 1 ? (
              <Switch projects={hall.projects} project={project} />
            ) : (
              <RepoLink url={view.shop.repo_url} />
            )}
          </div>
        </div>
        <Nav
          pages={[
            { path: "/projects", on: false, name: "项目" },
            { path: here("/"), on: !onFloor, name: "看板" },
            { path: here("/pipelines"), on: kind === "pipelines", name: "流水线" },
            { path: here("/machines"), on: kind === "machines", name: "机器" },
            ...(hall.me.owner ? [{ path: "/topology", on: false, name: "拓扑" }] : []),
          ]}
        />
        {current && !onFloor && (
          <Picker
            choices={choices(all, orders)}
            chosen={current.id}
            choose={(next) => {
              go(here(`/p/${next}`));
            }}
          />
        )}
        <Who api={api} me={view.me} live={view.live} />
        {!first && (
          <Big
            disabled={view.shop.pipelines.length === 0}
            onClick={() => {
              setPlacing(true);
            }}
          >
            下单
          </Big>
        )}
      </header>
      <Again me={view.me} />
      {typeof view.shop.problem === "string" && (
        <section class="banner bad">
          <div>
            <h2>现在不能下新订单</h2>
            <p>{view.shop.problem}</p>
          </div>
        </section>
      )}
      {first && (
        <Begin now={manned ? "order" : "machine"} done={manned ? ["machine", "project"] : ["project"]}>
          {manned ? (
            <Big
              onClick={() => {
                setPlacing(true);
              }}
            >
              下第一张单
            </Big>
          ) : (
            <Big
              onClick={() => {
                go("/machines");
              }}
            >
              接一台电脑
            </Big>
          )}
        </Begin>
      )}
      {kind === "o" && order && (
        <Detail
          api={api}
          order={order}
          repo={view.shop.repo_url}
          pipelines={view.shop.pipelines}
          other={(number) => view.orders.get(number)}
          heard={view.heard}
          put={live.put}
        />
      )}
      {kind === "o" && !order && <p class="empty">没有 #{id} 这张订单。</p>}
      {kind === "machines" && machines && (
        <Readiness
          api={api}
          me={view.me}
          repo={project}
          machines={machines}
          pipelines={view.shop.pipelines}
          refresh={refresh}
          removed={refreshHall}
        />
      )}
      {kind === "pipelines" && workshop && (
        <Pipelines
          api={api}
          admin={view.me.admin}
          workshop={workshop}
          machines={machines ?? []}
          chosen={id}
          refresh={refresh}
        />
      )}
      {kind !== "o" && !onFloor && current && (
        <Board key={current.id} api={api} pipeline={current} orders={orders} put={live.put} />
      )}
      {placing && (
        <Place
          api={api}
          pipelines={view.shop.pipelines}
          foreman={view.shop.foreman === true}
          chosen={current?.id ?? ""}
          close={() => {
            setPlacing(false);
          }}
          placed={(made) => {
            live.put(made);
            setPlacing(false);
            go(here(`/p/${made.pipeline.id}`));
          }}
        />
      )}
    </div>
  );
}
