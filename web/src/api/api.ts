import { z } from "zod";
import {
  EventView,
  Me,
  OrderView,
  Shop,
  type Command,
  type CommandOrder,
  type PlaceOrder,
} from "../generated/protocol.ts";

export type Answer<T> =
  | { readonly kind: "ok"; readonly value: T }
  | { readonly kind: "outside" }
  | { readonly kind: "failed"; readonly reason: string };

export interface Api {
  readonly me: () => Promise<Answer<Me>>;
  readonly shop: () => Promise<Answer<Shop>>;
  readonly orders: () => Promise<Answer<OrderView[]>>;
  readonly order: (number: number) => Promise<Answer<OrderView>>;
  readonly events: (number: number) => Promise<Answer<EventView[]>>;
  readonly place: (order: PlaceOrder) => Promise<Answer<OrderView>>;
  readonly command: (number: number, key: string, command: Command) => Promise<Answer<OrderView>>;
  readonly leave: () => Promise<void>;
}

const Complaint = z.object({ message: z.string() });
const LETTERS = "abcdefghijklmnopqrstuvwxyz0123456789";
const LENGTH = 12;

export function freshKey(prefix: "order" | "cmd"): string {
  const bytes = crypto.getRandomValues(new Uint8Array(LENGTH));
  return `${prefix}-${[...bytes].map((byte) => LETTERS[byte % LETTERS.length] ?? "a").join("")}`;
}

export function createApi(send: typeof fetch): Api {
  const ask = async <T extends z.ZodType>(
    shape: T,
    path: string,
    body?: unknown,
  ): Promise<Answer<z.infer<T>>> => {
    const headers = { "Content-Type": "application/json" };
    const init = body === undefined ? {} : { method: "POST", headers, body: JSON.stringify(body) };
    let reply: Response;
    try {
      reply = await send(path, init);
    } catch {
      return { kind: "failed", reason: "连不上工厂，看看网络" };
    }
    if (reply.status === 401 || reply.status === 403) return { kind: "outside" };
    const content: unknown = await reply.json().catch(() => undefined);
    if (!reply.ok) {
      const complaint = Complaint.safeParse(content);
      return {
        kind: "failed",
        reason: complaint.success ? complaint.data.message : `工厂回了 ${reply.status}`,
      };
    }
    const read = shape.safeParse(content);
    return read.success
      ? { kind: "ok", value: read.data }
      : { kind: "failed", reason: "工厂更新过了，刷新一下页面" };
  };
  return {
    me: () => ask(Me, "/v1/me"),
    shop: () => ask(Shop, "/v1/shop"),
    orders: () => ask(z.array(OrderView), "/v1/orders"),
    order: (number) => ask(OrderView, `/v1/orders/${number}`),
    events: (number) => ask(z.array(EventView), `/v1/orders/${number}/events`),
    place: (order) => ask(OrderView, "/v1/orders", order),
    command: (number, key, command) =>
      ask(OrderView, `/v1/orders/${number}/commands`, { key, command } satisfies CommandOrder),
    leave: async () => {
      await send("/logout", { method: "POST" });
    },
  };
}
