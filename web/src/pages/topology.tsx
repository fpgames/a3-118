import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { Doing, MachineView } from "../generated/protocol.ts";
import { standing } from "../model/factory.ts";
import { clock } from "../model/order.ts";
import { Big } from "../parts/button.tsx";
import { within } from "../parts/here.ts";
import { go, useNow } from "../parts/hooks.ts";
import { Stat } from "../parts/icon.tsx";
import { Light } from "../parts/light.tsx";

const REFRESH_MS = 5_000;
const TIMEOUT_MS = 10_000;
const date = new Intl.DateTimeFormat("zh-CN", {
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  hour12: false,
});

type Snapshot = { readonly machines: readonly MachineView[] } | { readonly problem: string };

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
      if (answer.kind === "ok") setSnapshot({ machines: answer.value });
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
  if (!snapshot)
    return (
      <main class="topology">
        <div class="head">
          <h1>拓扑</h1>
        </div>
      </main>
    );
  if ("problem" in snapshot)
    return (
      <p role="alert" class="empty problem">
        {snapshot.problem}
      </p>
    );
  const { machines } = snapshot;
  const online = machines.filter((machine) => machine.online).length;
  const jobs = machines.flatMap((machine) => machine.doing);
  const waiting = jobs.filter((job) => job.prompted).length;
  return (
    <main class="topology">
      <div class="head">
        <h1>拓扑</h1>
      </div>
      <section class="hub" aria-label="工厂概况">
        <h2>
          <svg
            class="rack"
            aria-hidden="true"
            viewBox="0 0 28 26"
            fill="none"
            stroke="currentColor"
            stroke-width="1.5"
          >
            <path d="M2 2h24v9H2zM2 15h24v9H2zM6 6.5h3m-3 13h3M14 6.5h8m-8 13h8" />
          </svg>
          Server
        </h2>
        <Stat kind="monitor" label="在线的机器" tone={online > 0 ? "live" : "short"}>
          {online}/{machines.length}
        </Stat>
        <Stat kind="flow" label="正在做的订单" tone={jobs.length > 0 ? "going" : ""}>
          {jobs.length}
        </Stat>
        {waiting > 0 && (
          <Stat kind="clock" label="在等你的" tone="yours">
            {waiting}
          </Stat>
        )}
      </section>
      {machines.length === 0 ? (
        <div class="empty">
          <Big
            onClick={() => {
              go("/machines");
            }}
          >
            接一台电脑
          </Big>
        </div>
      ) : (
        <div class="branches">
          {machines.map((machine) => (
            <Branch key={machine.machine} machine={machine} now={now} />
          ))}
        </div>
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
          <span class={`lamp ${lamp}`} role="img" aria-label={standing(machine, now)} />
          <h2 title={standing(machine, now)}>{machine.machine}</h2>
          {version && <small>{version}</small>}
        </header>
        <div class="stats">
          {online && roundTrip != null && (
            <Stat kind="pulse" label="往返耗时，含网络和插件处理" small>
              {roundTrip || "<1"} ms
            </Stat>
          )}
          {network && (
            <Stat kind="refresh" label="Server 启动以来重连了几次" small>
              {network.reconnects}
            </Stat>
          )}
          {last != null && (
            <Stat kind="broken" label="最近一次断线" small>
              {date.format(last)}
            </Stat>
          )}
        </div>
      </div>
      <div class="assignments">
        {doing.map((job) => (
          <Assignment key={`${job.repo ?? ""}/${job.order}`} job={job} now={now} online={online} />
        ))}
      </div>
    </section>
  );
}

interface AssignmentProps {
  readonly job: Doing;
  readonly now: number;
  readonly online: boolean;
}

function Assignment({ job, now, online }: AssignmentProps) {
  const href = within(job.repo ?? "", `/o/${job.order}`);
  const state = job.prompted ? "在等你" : online ? "正在做" : "等它连上";
  return (
    <a
      class={`assignment ${job.prompted ? "yours" : ""}`}
      href={href}
      title={`${job.repo ?? ""} #${job.order}，${state}`}
      onClick={(event) => {
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        go(href);
      }}
    >
      <Light kind={job.prompted ? "waiting" : online ? "running" : "unknown"} label={state} />
      <strong>{job.title}</strong>
      <span>{job.step}</span>
      <time>{clock(now - job.since_ms)}</time>
    </a>
  );
}
