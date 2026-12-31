import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { Doing, MachineView } from "../generated/protocol.ts";
import { clock } from "../model/order.ts";
import { within } from "../parts/here.ts";
import { go, useNow } from "../parts/hooks.ts";

const REFRESH_MS = 5_000;
const TIMEOUT_MS = 10_000;
const time = new Intl.DateTimeFormat("zh-CN", {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
});
const date = new Intl.DateTimeFormat("zh-CN", {
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  hour12: false,
});

type Snapshot =
  { readonly machines: readonly MachineView[]; readonly at: number } | { readonly problem: string };

function useTopology(api: Api): Snapshot | undefined {
  const [snapshot, setSnapshot] = useState<Snapshot>();
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let current: AbortController | undefined;
    const stop = (): void => {
      clearTimeout(timer);
      current?.abort();
      current = undefined;
    };
    const look = async (): Promise<void> => {
      stop();
      if (document.hidden) {
        setSnapshot(undefined);
        return;
      }
      const request = new AbortController();
      current = request;
      const timeout = setTimeout(() => {
        request.abort();
      }, TIMEOUT_MS);
      const answer = await api.topology(request.signal);
      clearTimeout(timeout);
      if (current !== request) return;
      current = undefined;
      if (answer.kind === "ok") setSnapshot({ machines: answer.value, at: Date.now() });
      else setSnapshot({ problem: why(answer) });
      if (answer.kind !== "outside") timer = setTimeout(() => void look(), REFRESH_MS);
    };
    const refresh = (): void => void look();
    refresh();
    document.addEventListener("visibilitychange", refresh);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [api]);
  return snapshot;
}

export function Topology({ api }: { readonly api: Api }) {
  const snapshot = useTopology(api);
  const now = useNow(1_000);
  if (!snapshot) return <p class="empty">正在读取拓扑…</p>;
  if ("problem" in snapshot)
    return (
      <p role="alert" class="empty problem">
        {snapshot.problem}
      </p>
    );
  const { machines, at } = snapshot;
  const online = machines.filter((machine) => machine.online).length;
  const jobs = machines.flatMap((machine) => machine.doing);
  const waiting = jobs.filter((job) => job.prompted).length;
  return (
    <main class="topology">
      <div class="head">
        <h1>拓扑</h1>
        <p>{time.format(at)} 更新 · 每 5 秒刷新</p>
      </div>
      <section class="hub" aria-label="工厂概况">
        <h2>
          <svg aria-hidden="true" viewBox="0 0 28 26" fill="none" stroke="currentColor" stroke-width="1.5">
            <path d="M2 2h24v9H2zM2 15h24v9H2zM6 6.5h3m-3 13h3M14 6.5h8m-8 13h8" />
          </svg>
          Server
        </h2>
        <div class="totals">
          <span>
            在线{" "}
            <b>
              {online}/{machines.length}
            </b>
          </span>
          <span>
            在办订单 <b>{jobs.length}</b>
          </span>
          <span class={waiting > 0 ? "waiting" : ""}>
            其中等人 <b>{waiting}</b>
          </span>
        </div>
      </section>
      {machines.length === 0 ? (
        <p class="empty">还没有接入机器。到「机器」加一台装了 Cindy 的电脑。</p>
      ) : (
        <>
          <div class="branches">
            {machines.map((machine) => (
              <Branch key={machine.machine} machine={machine} now={now} />
            ))}
          </div>
          <p class="hint">往返耗时包含网络和插件处理时间。重连次数从本次 Server 启动算起。</p>
        </>
      )}
    </main>
  );
}

function Branch({ machine, now }: { readonly machine: MachineView; readonly now: number }) {
  const { online, tuning, network, version, doing } = machine;
  const lamp = !online ? "off" : tuning.enabled ? "" : "held";
  const roundTrip = network?.round_trip_ms;
  const last = network?.disconnected_at_ms ?? machine.seen_at_ms;
  return (
    <section class="branch">
      <div class="station">
        <header>
          <span class={`lamp ${lamp}`} />
          <h2>{machine.machine}</h2>
          <span class={`connection ${lamp}`}>
            {!online ? "离线" : tuning.enabled ? "在线" : "在线 · 暂停接活"}
          </span>
          {version && <small>v{version}</small>}
        </header>
        <dl>
          <div>
            <dt>往返耗时</dt>
            <dd>{!online ? "—" : roundTrip == null ? "暂无回执" : `${roundTrip || "<1"} ms`}</dd>
          </div>
          <div>
            <dt>重连</dt>
            <dd>{network ? `${network.reconnects} 次` : "—"}</dd>
          </div>
          <div>
            <dt>最近断线</dt>
            <dd title={last == null ? undefined : new Date(last).toLocaleString("zh-CN")}>
              {last == null ? "无记录" : date.format(last)}
            </dd>
          </div>
        </dl>
      </div>
      <div class="assignments">
        {doing.length === 0 && <span class="hint">暂无在办订单</span>}
        {doing.map((job) => (
          <Assignment key={`${job.repo ?? ""}/${job.order}`} job={job} now={now} online={online} />
        ))}
      </div>
    </section>
  );
}

function Assignment({
  job,
  now,
  online,
}: {
  readonly job: Doing;
  readonly now: number;
  readonly online: boolean;
}) {
  const href = within(job.repo ?? "", `/o/${job.order}`);
  return (
    <a
      class="assignment"
      href={href}
      onClick={(event) => {
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        go(href);
      }}
    >
      <div>
        <span>
          {job.repo && `${job.repo} · `}#{job.order}
        </span>
        <strong>{job.title}</strong>
      </div>
      <div>
        <span>当前步骤</span>
        <b>{job.step}</b>
      </div>
      <div class="elapsed">
        <span class={job.prompted ? "waiting" : ""}>
          {job.prompted ? "等人处理" : online ? "执行中" : "等重连"}
        </span>
        <b>{clock(now - job.since_ms)}</b>
      </div>
      <i aria-hidden="true">›</i>
    </a>
  );
}
