import { z } from "zod";

export const CHANNEL = "a3-118";

const LinkState = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("unset") }),
  z.object({ kind: z.literal("connecting"), server: z.string() }),
  z.object({ kind: z.literal("knocking"), server: z.string(), number: z.string() }),
  z.object({ kind: z.literal("renewing"), server: z.string() }),
  z.object({
    kind: z.literal("online"),
    server: z.string(),
    machine: z.string(),
    minimum: z.string().optional(),
  }),
  z.object({
    kind: z.literal("offline"),
    server: z.string(),
    reason: z.string(),
    minimum: z.string().optional(),
  }),
]);

export const Message = z.discriminatedUnion("type", [
  z.object({ type: z.literal("ask") }),
  z.object({ type: z.literal("state"), state: LinkState }),
]);
export type Message = z.infer<typeof Message>;
