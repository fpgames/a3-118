import type { OrderView } from "../generated/protocol.ts";
import { cells, cover, gist, moment, mood, needsYou, returns, status } from "../model/order.ts";
import { go } from "../parts/hooks.ts";
import { Shapes, Slant, useSize } from "../parts/plate.tsx";
import { cardFrame, clip, tornFrame } from "../parts/shape.ts";

const LINES = {
  waiting: "var(--card-edge)",
  working: "var(--card-hot)",
  asking: "var(--primary)",
  stopped: "var(--danger-edge)",
  done: "var(--card-edge)",
  gone: "var(--card-edge)",
};
const [ROOM_X, ROOM_Y] = [8, 9];

interface CardProps {
  readonly order: OrderView;
  readonly nowMs: number;
}

export function Card({ order, nowMs }: CardProps) {
  const [ref, size] = useSize<HTMLAnchorElement>();
  const [feeling, torn] = [mood(order), needsYou(order)];
  const [shape, image, note] = [torn ? tornFrame : cardFrame, cover(order), gist(order)];
  const last = order.attempts.at(-1)?.at_ms ?? order.placed_at_ms;
  const [dx, dy] = torn ? [ROOM_X, ROOM_Y] : [0, 0];
  const cut = size ? { clipPath: clip(shape(size.width, size.height), dx, dy) } : {};
  const outer = { shape: tornFrame, line: "var(--night)", width: 8 };
  const frame = { shape, line: LINES[feeling], width: torn ? 2.6 : 1.6 };
  return (
    <a
      ref={ref}
      class={`card ${feeling} ${torn ? "torn" : ""}`}
      href={`/o/${order.number}`}
      onClick={(event) => {
        if (event.metaKey || event.ctrlKey || event.shiftKey) return;
        event.preventDefault();
        go(`/o/${order.number}`);
      }}
    >
      <div class="card-body" style={cut}>
        <div class={image === undefined ? "card-bar" : "card-art"}>
          {image !== undefined && <img src={image} alt="" loading="lazy" />}
          <span class="number">#{order.number}</span>
          <time>{moment(last, nowMs)}</time>
        </div>
        <div class="card-text">
          <h3>
            <Slant>{order.title}</Slant>
          </h3>
          {note !== undefined && <p>{note}</p>}
          <div class="cells">
            {cells(order).map((cell, index) => (
              <i key={index} class={cell} />
            ))}
          </div>
          <div class="card-foot">
            <b>{status(order, nowMs)}</b>
            {returns(order) > 0 && <small>退回 {returns(order)} 次</small>}
          </div>
        </div>
      </div>
      <Shapes size={size} paints={torn ? [outer, frame] : [frame]} />
    </a>
  );
}
