import { z } from "zod";

export const PROTOCOL = 1;

export const ErrorCode = z.enum([
  "unauthorized",
  "bad_request",
  "unknown_machine",
  "unknown_run",
  "repeated_run",
  "not_yours",
  "nothing_to_continue",
  "session_elsewhere",
  "too_long",
  "full",
  "stopping",
]);
export type ErrorCode = z.infer<typeof ErrorCode>;

export const Failure = z.object({ code: ErrorCode, message: z.string() });
export type Failure = z.infer<typeof Failure>;

export const Hello = z.object({
  answer_limit_bytes: z.int().nonnegative(),
  machine: z.string(),
  protocol: z.int().nonnegative(),
});
export type Hello = z.infer<typeof Hello>;

export const MachineView = z.object({ machine: z.string(), online: z.boolean() });
export type MachineView = z.infer<typeof MachineView>;

export const Receipt = z.enum(["applied", "already_done"]);
export type Receipt = z.infer<typeof Receipt>;

export const ResultReply = z.object({ receipt: Receipt });
export type ResultReply = z.infer<typeof ResultReply>;

export const RunResult = z.discriminatedUnion("kind", [
  z.object({ answer: z.string(), kind: z.literal("answered"), session: z.string() }),
  z.object({ kind: z.literal("failed"), reason: z.string(), session: z.string().nullable().optional() }),
]);
export type RunResult = z.infer<typeof RunResult>;

export const RunState = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("waiting") }),
  z.object({ kind: z.literal("sent") }),
  z.object({ at_ms: z.int().nonnegative(), kind: z.literal("finished"), result: RunResult }),
]);
export type RunState = z.infer<typeof RunState>;

export const RunView = z.object({
  asked_at_ms: z.int().nonnegative(),
  machine: z.string(),
  run: z.string(),
  session: z.string().nullable().optional(),
  state: RunState,
  text: z.string(),
});
export type RunView = z.infer<typeof RunView>;

export const Say = z.object({
  continues: z.string().nullable().optional(),
  machine: z.string(),
  text: z.string(),
});
export type Say = z.infer<typeof Say>;

export const SayReply = z.object({ run: z.string() });
export type SayReply = z.infer<typeof SayReply>;

export const Work = z.object({
  run: z.string(),
  session: z.string().nullable().optional(),
  text: z.string(),
});
export type Work = z.infer<typeof Work>;
