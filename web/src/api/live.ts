import { EventView, type Me, type OrderView, type Shop } from "../generated/protocol.ts";
import type { Api } from "./api.ts";

export interface Inside {
  readonly kind: "inside";
  readonly me: Me;
  readonly shop: Shop;
  readonly orders: ReadonlyMap<number, OrderView>;
  readonly live: boolean;
  readonly heard: number;
  readonly round: number;
}

export type View = { readonly kind: "loading" } | { readonly kind: "outside" } | Inside;

export interface Line {
  readonly close: () => void;
}

export interface Hearing {
  readonly news: (data: string) => void;
  readonly reset: () => void;
  readonly state: (live: boolean) => void;
}

export interface LiveNeeds {
  readonly api: Pick<Api, "me" | "shop" | "orders" | "order">;
  readonly listen: (hearing: Hearing) => Line;
  readonly after: (ms: number, work: () => void) => () => void;
}

export interface Live {
  readonly view: () => View;
  readonly watch: (seen: () => void) => () => void;
  readonly start: () => Promise<void>;
  readonly stop: () => void;
  readonly put: (order: OrderView) => void;
}

const RETRY_MS = 3_000;
const SHOP_MS = 60_000;
const BROKEN_SHOP_MS = 5_000;

export function createLive({ api, listen, after }: LiveNeeds): Live {
  const watchers = new Set<() => void>();
  let view: View = { kind: "loading" };
  let line: Line | undefined;
  let cancel: (() => void) | undefined;
  let stale = new Set<number>();
  let loading: Set<number> | undefined;
  let fetching = false;

  const show = (next: View): void => {
    view = next;
    for (const seen of watchers) seen();
  };
  const change = (more: Partial<Omit<Inside, "kind">>): void => {
    if (view.kind === "inside") show({ ...view, ...more });
  };
  const put = (order: OrderView): void => {
    if (view.kind === "inside") change({ orders: new Map([...view.orders, [order.number, order]]) });
  };
  const leave = (): void => {
    line?.close();
    line = undefined;
    cancel?.();
    show({ kind: "outside" });
  };

  const refresh = async (): Promise<void> => {
    if (fetching) return;
    fetching = true;
    const missed: number[] = [];
    while (stale.size > 0) {
      const numbers = [...stale];
      stale = new Set();
      const answers = await Promise.all(
        numbers.map(async (number) => ({ number, answer: await api.order(number) })),
      );
      for (const { number, answer } of answers) {
        if (answer.kind === "ok") put(answer.value);
        if (answer.kind === "failed") missed.push(number);
        if (answer.kind === "outside") leave();
      }
    }
    fetching = false;
    if (missed.length === 0) return;
    after(RETRY_MS, () => {
      stale = stale.union(new Set(missed));
      void refresh();
    });
  };

  const reload = async (): Promise<void> => {
    const changed = new Set<number>();
    loading = changed;
    cancel?.();
    const [me, shop, orders] = await Promise.all([api.me(), api.shop(), api.orders()]);
    if (me.kind === "outside" || shop.kind === "outside" || orders.kind === "outside") {
      leave();
      return;
    }
    if (me.kind !== "ok" || shop.kind !== "ok" || orders.kind !== "ok") {
      cancel = after(RETRY_MS, () => void reload());
      return;
    }
    const [live, heard, round] = view.kind === "inside" ? [view.live, view.heard, view.round] : [true, 0, 0];
    const known = new Map(orders.value.map((order) => [order.number, order]));
    show({ kind: "inside", me: me.value, shop: shop.value, orders: known, live, heard, round: round + 1 });
    lookLater(shop.value);
    if (loading === changed) loading = undefined;
    stale = stale.union(changed);
    void refresh();
  };

  const lookLater = (shop: Shop | undefined): void => {
    const broken = typeof shop?.problem === "string";
    cancel = after(broken ? BROKEN_SHOP_MS : SHOP_MS, () => void look());
  };

  const look = async (): Promise<void> => {
    const shop = await api.shop();
    if (shop.kind === "ok") change({ shop: shop.value });
    if (shop.kind === "outside") leave();
    else lookLater(shop.kind === "ok" ? shop.value : undefined);
  };

  const check = async (): Promise<void> => {
    if ((await api.me()).kind === "outside") leave();
  };

  return {
    view: () => view,
    watch: (seen) => {
      watchers.add(seen);
      return () => watchers.delete(seen);
    },
    put,
    stop: () => {
      line?.close();
      line = undefined;
      cancel?.();
    },
    start: async () => {
      line ??= listen({
        news: (data) => {
          const event = EventView.safeParse(JSON.parse(data));
          if (!event.success) return;
          stale.add(event.data.order);
          loading?.add(event.data.order);
          if (view.kind === "inside") change({ heard: event.data.seq });
          void refresh();
        },
        reset: () => void reload(),
        state: (live) => {
          if (!live && view.kind === "inside") void check();
          change({ live });
        },
      });
      await reload();
    },
  };
}

export const eventSource =
  (project?: string) =>
  (hearing: Hearing): Line => {
    let source: EventSource | undefined;
    let again: ReturnType<typeof setTimeout> | undefined;
    const open = (): void => {
      const opened = new EventSource(project === undefined ? "/v1/events" : `/v1/projects/${project}/events`);
      source = opened;
      opened.addEventListener("news", ({ data }: MessageEvent<string>) => {
        hearing.news(data);
      });
      opened.addEventListener("reset", hearing.reset);
      opened.onopen = () => {
        hearing.state(true);
      };
      opened.onerror = () => {
        hearing.state(false);
        if (opened.readyState !== EventSource.CLOSED) return;
        again = setTimeout(() => {
          open();
          hearing.reset();
        }, RETRY_MS);
      };
    };
    const hush = (): void => {
      clearTimeout(again);
      source?.close();
    };
    const resume = ({ persisted }: PageTransitionEvent): void => {
      if (!persisted) return;
      open();
      hearing.reset();
    };
    open();
    addEventListener("pagehide", hush);
    addEventListener("pageshow", resume);
    return {
      close: () => {
        hush();
        removeEventListener("pagehide", hush);
        removeEventListener("pageshow", resume);
      },
    };
  };
