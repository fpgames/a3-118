import type { ComponentChildren } from "preact";
import { useEffect, useState } from "preact/hooks";
import type { Api } from "../api/api.ts";
import type { Inside, Live, View } from "../api/live.ts";
import type { MachineView, Workshop } from "../generated/protocol.ts";
import { choices, pipelines, repo } from "../model/order.ts";
import { Big } from "../parts/button.tsx";
import { GitHubMark } from "../parts/github.tsx";
import { go, usePath } from "../parts/hooks.ts";
import { Picker } from "../parts/picker.tsx";
import { Stage } from "../parts/stage.tsx";
import { Board } from "./board.tsx";
import { Detail } from "./detail.tsx";
import { Machines } from "./machines.tsx";
import { Pipelines } from "./pipelines.tsx";
import { Place } from "./place.tsx";

const WHY: Readonly<Record<string, string>> = {
  denied: "这个 GitHub 账号在工作仓库里没有写入权限。找仓库管理员加上，再登录一次。",
  again: "刚才没有登录成，再试一次。",
};

interface AppProps {
  readonly api: Api;
  readonly live: Live;
}

export function App({ api, live }: AppProps) {
  const [view, setView] = useState<View>(live.view());
  useEffect(() => {
    const look = (): void => {
      setView(live.view());
    };
    look();
    return live.watch(look);
  }, [live]);
  return (
    <>
      <Stage />
      {view.kind === "outside" && <Door />}
      {view.kind === "loading" && <p class="loading">正在打开工厂…</p>}
      {view.kind === "inside" && <Shopfloor api={api} live={live} view={view} />}
    </>
  );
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
      <p>一间 Agent 工厂。用 GitHub 账号登录，在工作仓库里能写入的人都能进来。</p>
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

const PAGES = [
  { path: "/", kinds: ["", "p", "o"], name: "看板" },
  { path: "/pipelines", kinds: ["pipelines"], name: "流水线" },
  { path: "/machines", kinds: ["machines"], name: "机器" },
] as const;

function Nav({ kind }: { readonly kind: string }) {
  return (
    <nav class="pages" aria-label="工厂">
      {PAGES.map(({ path, kinds, name }) => (
        <a
          key={path}
          href={path}
          aria-current={kinds.some((one) => one === kind) ? "page" : undefined}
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
}

function Shopfloor({ api, live, view }: ShopfloorProps) {
  const [path, orders] = [usePath(), [...view.orders.values()]];
  const [placing, setPlacing] = useState(false);
  const all = pipelines(view.shop.pipelines, orders);
  const [, kind = "", id = ""] = path.split("/");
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
            <RepoLink url={view.shop.repo_url} />
          </div>
        </div>
        <Nav kind={kind} />
        {current && !onFloor && (
          <Picker
            choices={choices(all, orders)}
            chosen={current.id}
            choose={(next) => {
              go(`/p/${next}`);
            }}
          />
        )}
        <span class="who">
          <span class={`lamp ${view.live ? "" : "off"}`} title={view.live ? "实时" : "断开了，正在重连"} />
          {view.me.login}
          <button
            type="button"
            onClick={() =>
              void api.leave().then(() => {
                location.assign("/");
              })
            }
          >
            退出
          </button>
        </span>
        <Big
          disabled={view.shop.pipelines.length === 0}
          onClick={() => {
            setPlacing(true);
          }}
        >
          下单
        </Big>
      </header>
      {typeof view.shop.problem === "string" && (
        <section class="banner bad">
          <div>
            <h2>现在不能下新订单</h2>
            <p>{view.shop.problem}</p>
          </div>
        </section>
      )}
      {kind === "o" && order && (
        <Detail api={api} order={order} repo={view.shop.repo_url} heard={view.heard} put={live.put} />
      )}
      {kind === "o" && !order && <p class="empty">没有 #{id} 这张订单。</p>}
      {kind === "machines" && machines && (
        <Machines
          api={api}
          admin={view.me.admin}
          machines={machines}
          pipelines={view.shop.pipelines}
          refresh={() => void refresh()}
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
      {onFloor && !(kind === "machines" ? machines : workshop) && <p class="empty">正在看…</p>}
      {kind !== "o" && !onFloor && current && <Board key={current.id} pipeline={current} orders={orders} />}
      {placing && (
        <Place
          api={api}
          pipelines={view.shop.pipelines}
          chosen={current?.id ?? ""}
          close={() => {
            setPlacing(false);
          }}
          placed={(made) => {
            live.put(made);
            setPlacing(false);
            go(`/p/${made.pipeline.id}`);
          }}
        />
      )}
    </div>
  );
}
