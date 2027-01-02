import { useEffect, useRef, useState } from "preact/hooks";
import type { Api } from "../api/api.ts";
import type { OrderView, PipelineView } from "../generated/protocol.ts";
import { lanes, needsYou, type Lane } from "../model/order.ts";
import { useNow, usePhone } from "../parts/hooks.ts";
import { Icon } from "../parts/icon.tsx";
import { Ask } from "./ask.tsx";
import { Card } from "./card.tsx";

interface BoardProps {
  readonly api: Api;
  readonly pipeline: PipelineView;
  readonly orders: readonly OrderView[];
  readonly put: (order: OrderView) => void;
}

export function Board({ api, pipeline, orders, put }: BoardProps) {
  const [merging, setMerging] = useState<number>();
  const asked = orders.find((order) => order.number === merging);
  const [phone, nowMs] = [usePhone(), useNow(1_000)];
  const all = lanes(pipeline, orders);
  const board = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(0);
  const jump = (index: number, smooth: boolean): void => {
    const lane = board.current?.children.item(index);
    lane?.scrollIntoView({ behavior: smooth ? "smooth" : "instant", inline: "start", block: "nearest" });
  };
  useEffect(() => {
    if (!phone) return;
    const wanted = all.findIndex((lane) => lane.orders.some(needsYou));
    const busy = all.findIndex((lane) => lane.orders.length > 0);
    jump(Math.max(0, wanted >= 0 ? wanted : busy), false);
  }, [phone, pipeline.id]);
  const look = (): void => {
    const element = board.current;
    const first = element?.firstElementChild;
    if (element && first) setNear(Math.round(element.scrollLeft / (first.clientWidth + 14)));
  };
  return (
    <main>
      {phone && (
        <Jump
          lanes={all}
          near={Math.min(near, all.length - 1)}
          jump={(index) => {
            jump(index, true);
          }}
        />
      )}
      <div class="board" ref={board} onScroll={look}>
        {all.map((lane) => (
          <section
            key={lane.id}
            class={`lane ${lane.orders.length === 0 ? "vacant" : ""}`}
            aria-label={lane.name}
          >
            <header>
              <h2 title={lane.about}>
                {lane.human && <Icon kind="person" />}
                {lane.name}
                {lane.orders.length > 0 && <i>{lane.orders.length}</i>}
              </h2>
            </header>
            <div class="cards">
              {lane.orders.map((order) => (
                <Card
                  key={order.number}
                  order={order}
                  nowMs={nowMs}
                  merge={() => {
                    setMerging(order.number);
                  }}
                />
              ))}
            </div>
          </section>
        ))}
      </div>
      {asked && (
        <Ask
          api={api}
          order={asked}
          question="merge"
          put={put}
          close={() => {
            setMerging(undefined);
          }}
        />
      )}
    </main>
  );
}

interface JumpProps {
  readonly lanes: readonly Lane[];
  readonly near: number;
  readonly jump: (index: number) => void;
}

function Jump({ lanes: all, near, jump }: JumpProps) {
  return (
    <div class="jump">
      {all.map((lane, index) => {
        const alarm = index !== near && lane.orders.some(needsYou);
        return (
          <button
            key={lane.id}
            type="button"
            class={`${index === near ? "on" : ""} ${alarm ? "alarm" : ""}`}
            onClick={() => {
              jump(index);
            }}
          >
            {lane.name}
            {lane.orders.length > 0 && <i>{lane.orders.length}</i>}
          </button>
        );
      })}
    </div>
  );
}
