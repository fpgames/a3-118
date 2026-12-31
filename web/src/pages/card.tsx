import type { OrderView } from "../generated/protocol.ts";
import { ago, cells, cover, gist, moment, mood, progress, returns, status } from "../model/order.ts";
import { useHere } from "../parts/here.ts";
import { go } from "../parts/hooks.ts";

interface CardProps {
  readonly order: OrderView;
  readonly nowMs: number;
  readonly merge: () => void;
}

export function Card({ order, nowMs, merge }: CardProps) {
  const here = useHere();
  const [image, note, at, back] = [cover(order), gist(order), progress(order), returns(order)];
  const last = order.attempts.at(-1)?.at_ms ?? order.placed_at_ms;
  return (
    <div class="slot">
      <a
        class={`card ${mood(order)} ${image === undefined ? "" : "pictured"}`}
        href={here(`/o/${order.number}`)}
        onClick={(event) => {
          if (event.metaKey || event.ctrlKey || event.shiftKey) return;
          event.preventDefault();
          go(here(`/o/${order.number}`));
        }}
      >
        <div class="card-top">
          <b>{status(order, nowMs)}</b>
          <span>#{order.number}</span>
        </div>
        <h3>{order.title}</h3>
        {image !== undefined && <img src={image} alt="" loading="lazy" />}
        {note !== undefined && <p>{note}</p>}
        <div class="cells" aria-hidden="true">
          {cells(order).map((cell, index) => (
            <i key={index} class={cell} />
          ))}
        </div>
        <div class="card-foot">
          {at !== undefined && <span>{at}</span>}
          {back > 0 && <span class="returned">退回过 {back} 次</span>}
          <time title={moment(last, nowMs)}>{ago(last, nowMs)}</time>
        </div>
      </a>
      {order.can.includes("merge") && (
        <button type="button" class="card-act" aria-label={`合并 #${order.number}`} onClick={merge}>
          {order.merging ? "再合一次" : "合并"}
        </button>
      )}
    </div>
  );
}
