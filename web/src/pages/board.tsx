import { useEffect, useRef, useState } from "preact/hooks";
import type { OrderView, PipelineView } from "../generated/protocol.ts";
import { lanes, needsYou, type Lane } from "../model/order.ts";
import { useNow, usePhone } from "../parts/hooks.ts";
import { Plate, Slant } from "../parts/plate.tsx";
import { segmentPlate } from "../parts/shape.ts";
import { Card } from "./card.tsx";

interface BoardProps {
  readonly pipeline: PipelineView;
  readonly orders: readonly OrderView[];
}

export function Board({ pipeline, orders }: BoardProps) {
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
          <section key={lane.id} class={`lane ${lane.human ? "human" : ""}`} aria-label={lane.name}>
            <header>
              <h2>
                <Slant>{lane.name}</Slant>
              </h2>
              <span class="count">{lane.orders.length}</span>
              <small>{lane.about}</small>
            </header>
            <div class="cards">
              {lane.orders.map((order) => (
                <Card key={order.number} order={order} nowMs={nowMs} />
              ))}
            </div>
          </section>
        ))}
      </div>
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
        const text = (
          <>
            {lane.name}
            <i>{lane.orders.length}</i>
          </>
        );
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
            {index === near ? (
              <Plate paints={[{ shape: segmentPlate, fill: "var(--white)" }]}>{text}</Plate>
            ) : (
              text
            )}
          </button>
        );
      })}
    </div>
  );
}
