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
  "already_finished",
  "bad_file",
  "unknown_file",
  "missing_files",
  "no_storage",
  "storage_failed",
  "missing_description",
  "not_public",
  "unknown_order",
  "repeated_order",
  "no_workspace",
  "github_failed",
]);
export type ErrorCode = z.infer<typeof ErrorCode>;

export const Failure = z.object({ code: ErrorCode, message: z.string() });
export type Failure = z.infer<typeof Failure>;

export const FileKind = z.enum(["image", "video", "model", "document", "other"]);
export type FileKind = z.infer<typeof FileKind>;

export const FileLink = z.object({ expires_at_ms: z.int().nonnegative(), url: z.string() });
export type FileLink = z.infer<typeof FileLink>;

export const FileView = z.object({
  bytes: z.int().nonnegative(),
  kind: FileKind,
  md5: z.string(),
  name: z.string(),
  number: z.int().nonnegative(),
  stored: z.boolean(),
});
export type FileView = z.infer<typeof FileView>;

export const HandedIn = z.object({ absent: z.array(z.string()), missing: z.array(FileKind) });
export type HandedIn = z.infer<typeof HandedIn>;

export const Header = z.object({ name: z.string(), value: z.string() });
export type Header = z.infer<typeof Header>;

export const Hello = z.object({
  answer_limit_bytes: z.int().nonnegative(),
  machine: z.string(),
  protocol: z.int().nonnegative(),
});
export type Hello = z.infer<typeof Hello>;

export const MachineView = z.object({ machine: z.string(), online: z.boolean() });
export type MachineView = z.infer<typeof MachineView>;

export const Offer = z.object({ bytes: z.int().nonnegative(), md5: z.string(), name: z.string() });
export type Offer = z.infer<typeof Offer>;

export const Offers = z.object({ files: z.array(Offer) });
export type Offers = z.infer<typeof Offers>;

export const OrderState = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("opening") }),
  z.object({ kind: z.literal("queued") }),
  z.object({ kind: z.literal("working"), run: z.string() }),
  z.object({ kind: z.literal("recording"), run: z.string() }),
  z.object({ kind: z.literal("finishing") }),
  z.object({ kind: z.literal("ready") }),
  z.object({ kind: z.literal("merged") }),
  z.object({ kind: z.literal("cancelled") }),
  z.object({ kind: z.literal("stopped"), reason: z.string() }),
]);
export type OrderState = z.infer<typeof OrderState>;

export const Verdict = z.enum(["passed", "failed"]);
export type Verdict = z.infer<typeof Verdict>;

export const StepView = z.object({
  at_ms: z.int().nonnegative(),
  files: z.array(FileView).optional(),
  run: z.string(),
  step: z.string(),
  verdict: Verdict,
});
export type StepView = z.infer<typeof StepView>;

export const OrderView = z.object({
  done: z.string(),
  expects: z.array(FileKind).optional(),
  key: z.string(),
  number: z.int().nonnegative(),
  pull: z.int().nonnegative().nullable().optional(),
  skip: z.string(),
  state: OrderState,
  steps: z.array(StepView).optional(),
  title: z.string(),
  want: z.string(),
});
export type OrderView = z.infer<typeof OrderView>;

export const PlaceOrder = z.object({
  done: z.string(),
  expects: z.array(FileKind).optional(),
  key: z.string(),
  skip: z.string(),
  title: z.string(),
  want: z.string(),
});
export type PlaceOrder = z.infer<typeof PlaceOrder>;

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
  expects: z.array(FileKind).optional(),
  files: z.array(FileView).optional(),
  machine: z.string(),
  run: z.string(),
  session: z.string().nullable().optional(),
  state: RunState,
  text: z.string(),
});
export type RunView = z.infer<typeof RunView>;

export const Say = z.object({
  continues: z.string().nullable().optional(),
  expects: z.array(FileKind).optional(),
  machine: z.string(),
  text: z.string(),
});
export type Say = z.infer<typeof Say>;

export const SayReply = z.object({ run: z.string() });
export type SayReply = z.infer<typeof SayReply>;

export const Upload = z.object({ headers: z.array(Header), url: z.string() });
export type Upload = z.infer<typeof Upload>;

export const Ticket = z.object({
  name: z.string(),
  number: z.int().nonnegative(),
  upload: Upload.nullable().optional(),
});
export type Ticket = z.infer<typeof Ticket>;

export const Tickets = z.object({ files: z.array(Ticket) });
export type Tickets = z.infer<typeof Tickets>;

export const Work = z.object({
  expects: z.array(FileKind).optional(),
  run: z.string(),
  session: z.string().nullable().optional(),
  text: z.string(),
});
export type Work = z.infer<typeof Work>;
