import { z } from "zod";

export const PROTOCOL = 3;

export const InstallStep = z.enum(["code", "app", "login", "digits", "files", "done"]);
export type InstallStep = z.infer<typeof InstallStep>;

export const InstallView = z.object({
  step: InstallStep,
  earlier: z.string().nullable().optional(),
  app: z.string().nullable().optional(),
  person: z.string().nullable().optional(),
});
export type InstallView = z.infer<typeof InstallView>;

export const InstallCode = z.object({ code: z.string() });
export type InstallCode = z.infer<typeof InstallCode>;

export const DraftApp = z.object({ address: z.string(), owner: z.string().nullable().optional() });
export type DraftApp = z.infer<typeof DraftApp>;

export const ExistingApp = z.object({
  address: z.string(),
  client_id: z.string(),
  client_secret: z.string(),
  key: z.string(),
});
export type ExistingApp = z.infer<typeof ExistingApp>;

export const AppDraft = z.object({ url: z.string(), manifest: z.string() });
export type AppDraft = z.infer<typeof AppDraft>;

export const FilesForm = z.object({
  kind: z.string(),
  endpoint: z.string(),
  region: z.string(),
  bucket: z.string(),
  prefix: z.string(),
  key_id: z.string(),
  key_secret: z.string(),
});
export type FilesForm = z.infer<typeof FilesForm>;

export const FilesChoice = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("earlier") }),
  z.object({ kind: z.literal("later") }),
  z.object({ kind: z.literal("given"), files: FilesForm }),
]);
export type FilesChoice = z.infer<typeof FilesChoice>;

export const AppView = z.object({ id: z.string(), url: z.string().nullable().optional() });
export type AppView = z.infer<typeof AppView>;

export const FilesView = z.object({
  kind: z.string(),
  endpoint: z.string(),
  region: z.string(),
  bucket: z.string(),
  prefix: z.string(),
});
export type FilesView = z.infer<typeof FilesView>;

export const HouseView = z.object({
  address: z.string(),
  app: AppView.nullable().optional(),
  files: FilesView.nullable().optional(),
  earlier: FilesView.nullable().optional(),
  lfs_hosts: z.array(z.string()),
  bound: z.boolean(),
  round: z.int().nonnegative(),
  began_at_ms: z.int().nonnegative(),
  unfinished: z.int().nonnegative(),
});
export type HouseView = z.infer<typeof HouseView>;

export const LfsHosts = z.object({ hosts: z.array(z.string()) });
export type LfsHosts = z.infer<typeof LfsHosts>;

export const Bind = z.object({ code: z.string().nullable().optional() });
export type Bind = z.infer<typeof Bind>;

export const Binding = z.object({ secret: z.string(), link: z.string() });
export type Binding = z.infer<typeof Binding>;

export const Digits = z.object({ code: z.string() });
export type Digits = z.infer<typeof Digits>;

export const Reset = z.object({ word: z.string(), code: z.string() });
export type Reset = z.infer<typeof Reset>;

export const PluginUpdate = z.object({ minimum: z.string(), required: z.boolean() });
export type PluginUpdate = z.infer<typeof PluginUpdate>;

export const Renew = z.object({ quiet_ms: z.int().nonnegative() });
export type Renew = z.infer<typeof Renew>;

export const RepoLink = z.object({
  name: z.string(),
  path: z.string(),
  repo: z.string().nullable().optional(),
});
export type RepoLink = z.infer<typeof RepoLink>;

export const Hello = z.object({
  protocol: z.int().nonnegative(),
  machine: z.string(),
  answer_limit_bytes: z.int().nonnegative(),
  open: z.array(z.string()),
  repo: RepoLink.nullable().optional(),
  repos: z.array(RepoLink).nullable().optional(),
});
export type Hello = z.infer<typeof Hello>;

export const Dropped = z.object({ run: z.string() });
export type Dropped = z.infer<typeof Dropped>;

export const Permission = z.enum(["ask", "auto", "bypassPermissions"]);
export type Permission = z.infer<typeof Permission>;

export const FileKind = z.enum(["image", "video", "model", "document", "code", "other"]);
export type FileKind = z.infer<typeof FileKind>;

export const Engine = z.enum(["claude_code", "codex", "pi", "acp"]);
export type Engine = z.infer<typeof Engine>;

export const Fast = z.enum(["off", "on", "ultra"]);
export type Fast = z.infer<typeof Fast>;

export const Model = z.object({
  engine: Engine,
  provider: z.string(),
  model: z.string(),
  effort: z.string(),
  fast: Fast,
  device: z.string().nullable().optional(),
  group: z.string().nullable().optional(),
  name: z.string(),
  source: z.string(),
});
export type Model = z.infer<typeof Model>;

export const Author = z.object({ name: z.string(), email: z.string() });
export type Author = z.infer<typeof Author>;

export const Work = z.object({
  permission: Permission.nullable().optional(),
  review: z.boolean().nullable().optional(),
  look: z.int().nonnegative().nullable().optional(),
  run: z.string(),
  session: z.string().nullable().optional(),
  text: z.string(),
  sheet: z.string().nullable().optional(),
  expects: z.array(FileKind).optional(),
  delivers: z.boolean(),
  team: z.boolean(),
  model: Model.nullable().optional(),
  branch: z.string().nullable().optional(),
  repo: z.string().nullable().optional(),
  author: Author.nullable().optional(),
});
export type Work = z.infer<typeof Work>;

export const Verdict = z.enum(["passed", "rejected", "blocked"]);
export type Verdict = z.infer<typeof Verdict>;

export const Checked = z.enum(["passed", "failed", "untested"]);
export type Checked = z.infer<typeof Checked>;

export const Check = z.object({ what: z.string(), verdict: Checked, note: z.string().optional() });
export type Check = z.infer<typeof Check>;

export const RunResult = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("answered"), session: z.string(), answer: z.string() }),
  z.object({
    kind: z.literal("delivered"),
    session: z.string(),
    verdict: Verdict,
    note: z.string(),
    checks: z.array(Check).optional(),
    title: z.string().nullable().optional(),
    pull: z.string().nullable().optional(),
    used: z.string().nullable().optional(),
  }),
  z.object({ kind: z.literal("unfit"), reason: z.string() }),
  z.object({ kind: z.literal("failed"), session: z.string().nullable().optional(), reason: z.string() }),
]);
export type RunResult = z.infer<typeof RunResult>;

export const Receipt = z.enum(["applied", "already_done"]);
export type Receipt = z.infer<typeof Receipt>;

export const ResultReply = z.object({ receipt: Receipt });
export type ResultReply = z.infer<typeof ResultReply>;

export const Say = z.object({
  machine: z.string(),
  text: z.string(),
  continues: z.string().nullable().optional(),
  expects: z.array(FileKind).optional(),
});
export type Say = z.infer<typeof Say>;

export const SayReply = z.object({ run: z.string() });
export type SayReply = z.infer<typeof SayReply>;

export const FileView = z.object({
  number: z.int().nonnegative(),
  name: z.string(),
  kind: FileKind,
  bytes: z.int().nonnegative(),
  md5: z.string(),
  stored: z.boolean(),
});
export type FileView = z.infer<typeof FileView>;

export const RunEnd = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("answered"), answer: z.string() }),
  z.object({ kind: z.literal("delivered") }),
  z.object({ kind: z.literal("failed"), reason: z.string() }),
]);
export type RunEnd = z.infer<typeof RunEnd>;

export const RunState = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("waiting") }),
  z.object({ kind: z.literal("sent") }),
  z.object({ kind: z.literal("finished"), at_ms: z.int().nonnegative(), result: RunEnd }),
]);
export type RunState = z.infer<typeof RunState>;

export const RunView = z.object({
  run: z.string(),
  machine: z.string(),
  text: z.string(),
  session: z.string().nullable().optional(),
  expects: z.array(FileKind).optional(),
  files: z.array(FileView).optional(),
  asked_at_ms: z.int().nonnegative(),
  state: RunState,
});
export type RunView = z.infer<typeof RunView>;

export const Renewal = z.enum(["next", "going", "stuck", "failing"]);
export type Renewal = z.infer<typeof Renewal>;

export const NetworkView = z.object({
  reconnects: z.int().nonnegative(),
  round_trip_ms: z.int().nonnegative().nullable().optional(),
  disconnected_at_ms: z.int().nonnegative().nullable().optional(),
});
export type NetworkView = z.infer<typeof NetworkView>;

export const ProjectState = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("preparing") }),
  z.object({ kind: z.literal("ready") }),
  z.object({ kind: z.literal("broken"), reason: z.string() }),
]);
export type ProjectState = z.infer<typeof ProjectState>;

export const Tuning = z.object({
  full_access: z.boolean().nullable().optional(),
  foreman: z.boolean().nullable().optional(),
  enabled: z.boolean(),
  slots: z.int().nonnegative().nullable().optional(),
  pipelines: z.array(z.string()).nullable().optional(),
  model: Model.nullable().optional(),
});
export type Tuning = z.infer<typeof Tuning>;

export const Doing = z.object({
  order: z.int().nonnegative(),
  title: z.string(),
  step: z.string(),
  since_ms: z.int().nonnegative(),
  prompted: z.boolean().optional(),
  repo: z.string().nullable().optional(),
});
export type Doing = z.infer<typeof Doing>;

export const FitKind = z.enum(["checking", "fit", "lacking"]);
export type FitKind = z.infer<typeof FitKind>;

export const FitView = z.object({
  state: FitKind,
  note: z.string().nullable().optional(),
  at_ms: z.int().nonnegative(),
  checks: z.array(Check).optional(),
});
export type FitView = z.infer<typeof FitView>;

export const Lent = z.object({
  repo: z.string(),
  fit: FitView.nullable().optional(),
  project: ProjectState.nullable().optional(),
  pipelines: z.array(z.string()).nullable().optional(),
});
export type Lent = z.infer<typeof Lent>;

export const MachineView = z.object({
  renewal: Renewal.nullable().optional(),
  network: NetworkView.nullable().optional(),
  machine: z.string(),
  online: z.boolean(),
  version: z.string().nullable().optional(),
  seen_at_ms: z.int().nonnegative().nullable().optional(),
  project: ProjectState.nullable().optional(),
  tuning: Tuning,
  doing: z.array(Doing),
  projects: z.array(Lent),
});
export type MachineView = z.infer<typeof MachineView>;

export const ErrorCode = z.enum([
  "unknown_project",
  "repeated_project",
  "which_project",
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
  "bad_code",
  "unknown_file",
  "missing_files",
  "no_storage",
  "storage_failed",
  "not_ready",
  "not_public",
  "unknown_order",
  "repeated_order",
  "no_workspace",
  "github_failed",
  "bad_config",
  "not_now",
  "no_login",
  "not_allowed",
  "admin_only",
  "no_answer",
  "repeated_machine",
  "busy",
  "bad_pipeline",
  "proposal_waiting",
  "stale",
  "no_store",
  "not_installed",
  "wrong_code",
  "bad_setting",
]);
export type ErrorCode = z.infer<typeof ErrorCode>;

export const Failure = z.object({ code: ErrorCode, message: z.string() });
export type Failure = z.infer<typeof Failure>;

export const Offer = z.object({ name: z.string(), bytes: z.int().nonnegative(), md5: z.string() });
export type Offer = z.infer<typeof Offer>;

export const Offers = z.object({ files: z.array(Offer) });
export type Offers = z.infer<typeof Offers>;

export const Header = z.object({ name: z.string(), value: z.string() });
export type Header = z.infer<typeof Header>;

export const Upload = z.object({ url: z.string(), headers: z.array(Header) });
export type Upload = z.infer<typeof Upload>;

export const Ticket = z.object({
  number: z.int().nonnegative(),
  name: z.string(),
  upload: Upload.nullable().optional(),
});
export type Ticket = z.infer<typeof Ticket>;

export const Tickets = z.object({ files: z.array(Ticket) });
export type Tickets = z.infer<typeof Tickets>;

export const HandedIn = z.object({ absent: z.array(z.string()), missing: z.array(FileKind) });
export type HandedIn = z.infer<typeof HandedIn>;

export const FileLink = z.object({ url: z.string(), expires_at_ms: z.int().nonnegative() });
export type FileLink = z.infer<typeof FileLink>;

export const Attach = z.object({ session: z.string() });
export type Attach = z.infer<typeof Attach>;

export const PromptKind = z.enum(["approval", "question", "plan", "other"]);
export type PromptKind = z.infer<typeof PromptKind>;

export const App = z.enum(["cindy", "cindycn"]);
export type App = z.infer<typeof App>;

export const Prompt = z.object({ what: PromptKind, session: z.string(), app: App });
export type Prompt = z.infer<typeof Prompt>;

export const Prompted = z.object({ prompt: Prompt.nullable().optional() });
export type Prompted = z.infer<typeof Prompted>;

export const Pick = z.object({ label: z.string(), about: z.string().optional() });
export type Pick = z.infer<typeof Pick>;

export const Question = z.object({ question: z.string(), choices: z.array(Pick).optional() });
export type Question = z.infer<typeof Question>;

export const Reply = z.object({
  run: z.string(),
  number: z.int().nonnegative(),
  by: z.string(),
  text: z.string(),
});
export type Reply = z.infer<typeof Reply>;

export const Tidy = z.object({ run: z.string(), session: z.string() });
export type Tidy = z.infer<typeof Tidy>;

export const Code = z.object({
  commit: z.string(),
  commits: z.int().nonnegative(),
  files: z.int().nonnegative(),
  added: z.int().nonnegative(),
  removed: z.int().nonnegative(),
});
export type Code = z.infer<typeof Code>;

export const Pushed = z.object({
  commit: z.string(),
  commits: z.int().nonnegative(),
  files: z.int().nonnegative(),
  added: z.int().nonnegative(),
  removed: z.int().nonnegative(),
  page: z.string().nullable().optional(),
});
export type Pushed = z.infer<typeof Pushed>;

export const Input = z.object({
  name: z.string(),
  bytes: z.int().nonnegative(),
  md5: z.string(),
  url: z.string(),
});
export type Input = z.infer<typeof Input>;

export const Inputs = z.object({ files: z.array(Input) });
export type Inputs = z.infer<typeof Inputs>;

export const PlaceOrder = z.object({
  key: z.string(),
  pipeline: z.string().nullable().optional(),
  title: z.string(),
  want: z.string(),
  skip: z.string(),
  done: z.string(),
});
export type PlaceOrder = z.infer<typeof PlaceOrder>;

export const Command = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("approve"), note: z.string() }),
  z.object({ kind: z.literal("back"), to: z.string(), note: z.string() }),
  z.object({ kind: z.literal("retry"), note: z.string() }),
  z.object({ kind: z.literal("answer"), number: z.int().nonnegative(), note: z.string() }),
  z.object({ kind: z.literal("say"), note: z.string(), now: z.boolean() }),
  z.object({ kind: z.literal("start"), pipeline: z.string().nullable().optional() }),
  z.object({ kind: z.literal("hand"), to: z.int().nonnegative(), now: z.boolean() }),
  z.object({ kind: z.literal("pause") }),
  z.object({ kind: z.literal("resume") }),
  z.object({ kind: z.literal("cancel") }),
  z.object({ kind: z.literal("merge") }),
]);
export type Command = z.infer<typeof Command>;

export const CommandOrder = z.object({ key: z.string(), command: Command });
export type CommandOrder = z.infer<typeof CommandOrder>;

export const ReviewView = z.object({
  status: z.string(),
  ci: z.string(),
  next: z.string(),
  needs_help: z.boolean(),
  auto_merge: z.boolean(),
  base: z.string().nullable().optional(),
  head: z.string().nullable().optional(),
  report: z.string().nullable().optional(),
});
export type ReviewView = z.infer<typeof ReviewView>;

export const AdviceKind = z.enum(["go", "belongs", "same", "wait", "clash", "unclear", "failed"]);
export type AdviceKind = z.infer<typeof AdviceKind>;

export const AdviceView = z.object({
  kind: AdviceKind,
  about: z.int().nonnegative().nullable().optional(),
  ours: z.boolean(),
  pipeline: z.string().nullable().optional(),
  reason: z.string(),
});
export type AdviceView = z.infer<typeof AdviceView>;

export const LookView = z.object({
  picks: z.boolean(),
  after: z.int().nonnegative().nullable().optional(),
  advice: AdviceView.nullable().optional(),
});
export type LookView = z.infer<typeof LookView>;

export const StepView = z.object({
  id: z.string(),
  name: z.string(),
  human: z.boolean(),
  team: z.boolean(),
  skill: z.string().nullable().optional(),
  output: z.array(FileKind).optional(),
  back: z.string().nullable().optional(),
});
export type StepView = z.infer<typeof StepView>;

export const PipelineView = z.object({
  id: z.string(),
  name: z.string(),
  when: z.string(),
  max_back: z.int().nonnegative(),
  steps: z.array(StepView),
});
export type PipelineView = z.infer<typeof PipelineView>;

export const Wait = z.enum([
  "no_machine",
  "needs_permission",
  "needs_plugin",
  "not_taken",
  "paused",
  "away",
  "unready",
  "renewing",
  "busy",
]);
export type Wait = z.infer<typeof Wait>;

export const Asked = z.object({
  number: z.int().nonnegative(),
  question: z.string(),
  choices: z.array(Pick).optional(),
  since_ms: z.int().nonnegative(),
});
export type Asked = z.infer<typeof Asked>;

export const OrderState = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("looking"),
    since_ms: z.int().nonnegative().nullable().optional(),
    wait: Wait.nullable().optional(),
  }),
  z.object({ kind: z.literal("advised") }),
  z.object({ kind: z.literal("waiting"), on: z.int().nonnegative() }),
  z.object({ kind: z.literal("opening") }),
  z.object({ kind: z.literal("queued"), wait: Wait.nullable().optional() }),
  z.object({
    kind: z.literal("working"),
    run: z.string(),
    machine: z.string(),
    since_ms: z.int().nonnegative(),
    prompt: Prompt.nullable().optional(),
    asked: Asked.nullable().optional(),
  }),
  z.object({ kind: z.literal("asking") }),
  z.object({ kind: z.literal("recording") }),
  z.object({ kind: z.literal("finishing") }),
  z.object({ kind: z.literal("ready") }),
  z.object({ kind: z.literal("cancelling") }),
  z.object({ kind: z.literal("merged") }),
  z.object({ kind: z.literal("cancelled") }),
  z.object({ kind: z.literal("stopped"), reason: z.string() }),
]);
export type OrderState = z.infer<typeof OrderState>;

export const CommandKind = z.enum([
  "approve",
  "back",
  "retry",
  "answer",
  "say",
  "start",
  "hand",
  "pause",
  "resume",
  "cancel",
  "merge",
]);
export type CommandKind = z.infer<typeof CommandKind>;

export const AttemptView = z.object({
  step: z.string(),
  number: z.int().nonnegative(),
  run: z.string(),
  verdict: Verdict,
  back: z.string().nullable().optional(),
  by: z.string().nullable().optional(),
  note: z.string(),
  checks: z.array(Check).optional(),
  files: z.array(FileView).optional(),
  at_ms: z.int().nonnegative(),
  used: z.string().nullable().optional(),
  code: Code.nullable().optional(),
});
export type AttemptView = z.infer<typeof AttemptView>;

export const AnswerView = z.object({
  number: z.int().nonnegative(),
  step: z.string(),
  question: z.string(),
  by: z.string(),
  text: z.string(),
  at_ms: z.int().nonnegative(),
});
export type AnswerView = z.infer<typeof AnswerView>;

export const RemarkView = z.object({
  number: z.int().nonnegative(),
  by: z.string(),
  text: z.string(),
  at_ms: z.int().nonnegative(),
  seen: z.boolean(),
});
export type RemarkView = z.infer<typeof RemarkView>;

export const MergingView = z.object({ by: z.string(), problem: z.string().nullable().optional() });
export type MergingView = z.infer<typeof MergingView>;

export const CiState = z.enum(["failed", "running", "passed", "skipped"]);
export type CiState = z.infer<typeof CiState>;

export const CiRunView = z.object({
  name: z.string(),
  state: CiState,
  url: z.string().nullable().optional(),
});
export type CiRunView = z.infer<typeof CiRunView>;

export const CiView = z.object({ runs: z.array(CiRunView), problem: z.string().nullable().optional() });
export type CiView = z.infer<typeof CiView>;

export const OrderView = z.object({
  review: ReviewView.nullable().optional(),
  look: LookView.nullable().optional(),
  number: z.int().nonnegative(),
  key: z.string(),
  title: z.string(),
  want: z.string(),
  skip: z.string(),
  done: z.string(),
  by: z.string(),
  pipeline: PipelineView,
  pull: z.int().nonnegative().nullable().optional(),
  step: z.string().nullable().optional(),
  state: OrderState,
  paused: z.boolean(),
  can: z.array(CommandKind),
  attempts: z.array(AttemptView),
  answers: z.array(AnswerView).optional(),
  remarks: z.array(RemarkView).optional(),
  hearing: z.boolean().optional(),
  placed_at_ms: z.int().nonnegative(),
  merging: MergingView.nullable().optional(),
  ci: CiView.nullable().optional(),
});
export type OrderView = z.infer<typeof OrderView>;

export const Shop = z.object({
  repo_url: z.string(),
  foreman: z.boolean().optional(),
  pipelines: z.array(PipelineView),
  problem: z.string().nullable().optional(),
});
export type Shop = z.infer<typeof Shop>;

export const NewsView = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("placed"), by: z.string() }),
  z.object({ kind: z.literal("pull_opened"), pull: z.int().nonnegative() }),
  z.object({ kind: z.literal("queued"), step: z.string() }),
  z.object({ kind: z.literal("started"), step: z.string(), number: z.int().nonnegative() }),
  z.object({
    kind: z.literal("delivered"),
    step: z.string(),
    number: z.int().nonnegative(),
    verdict: Verdict,
    note: z.string(),
    files: z.int().nonnegative(),
  }),
  z.object({ kind: z.literal("returned"), from: z.string(), to: z.string() }),
  z.object({ kind: z.literal("asking"), step: z.string() }),
  z.object({ kind: z.literal("prompted"), step: z.string(), what: PromptKind }),
  z.object({ kind: z.literal("answered"), step: z.string() }),
  z.object({ kind: z.literal("questioned"), step: z.string(), question: z.string() }),
  z.object({
    kind: z.literal("pushed"),
    step: z.string(),
    commits: z.int().nonnegative(),
    files: z.int().nonnegative(),
  }),
  z.object({ kind: z.literal("stopped"), reason: z.string() }),
  z.object({
    kind: z.literal("commanded"),
    by: z.string(),
    command: CommandKind,
    step: z.string().nullable().optional(),
    note: z.string(),
  }),
  z.object({ kind: z.literal("review"), status: z.string() }),
  z.object({
    kind: z.literal("looked"),
    advice: AdviceKind,
    about: z.int().nonnegative().nullable().optional(),
    reason: z.string(),
  }),
  z.object({ kind: z.literal("released"), on: z.int().nonnegative() }),
  z.object({ kind: z.literal("finished") }),
  z.object({ kind: z.literal("unmerged"), reason: z.string() }),
  z.object({ kind: z.literal("merged") }),
  z.object({ kind: z.literal("cancelled") }),
]);
export type NewsView = z.infer<typeof NewsView>;

export const EventView = z.object({
  seq: z.int().nonnegative(),
  order: z.int().nonnegative(),
  at_ms: z.int().nonnegative(),
  news: NewsView,
});
export type EventView = z.infer<typeof EventView>;

export const Me = z.object({ login: z.string(), admin: z.boolean(), owner: z.boolean(), known: z.boolean() });
export type Me = z.infer<typeof Me>;

export const Waiting = z.object({ order: z.int().nonnegative(), title: z.string(), step: z.string() });
export type Waiting = z.infer<typeof Waiting>;

export const ProjectView = z.object({
  repo: z.string(),
  repo_url: z.string(),
  admin: z.boolean(),
  working: z.int().nonnegative(),
  asking: z.int().nonnegative(),
  waiting: z.array(Waiting),
  doing: z.array(Waiting),
  machines: z.array(z.string()),
  online: z.int().nonnegative(),
  pipelines: z.array(z.string()),
  problem: z.string().nullable().optional(),
});
export type ProjectView = z.infer<typeof ProjectView>;

export const GiveMachine = z.object({
  machine: z.string(),
  pipelines: z.array(z.string()).nullable().optional(),
});
export type GiveMachine = z.infer<typeof GiveMachine>;

export const AddProject = z.object({ repo: z.string(), machines: z.array(GiveMachine).optional() });
export type AddProject = z.infer<typeof AddProject>;

export const Choice = z.object({ repo: z.string(), private: z.boolean(), added: z.boolean() });
export type Choice = z.infer<typeof Choice>;

export const Choices = z.object({
  projects: z.array(Choice),
  more_url: z.string().nullable().optional(),
  problem: z.string().nullable().optional(),
});
export type Choices = z.infer<typeof Choices>;

export const Preview = z.object({
  pipelines: z.array(PipelineView),
  ready_made: z.boolean(),
  problem: z.string().nullable().optional(),
});
export type Preview = z.infer<typeof Preview>;

export const GiveMachines = z.object({ machines: z.array(GiveMachine) });
export type GiveMachines = z.infer<typeof GiveMachines>;

export const Look = z.object({ look: z.string() });
export type Look = z.infer<typeof Look>;

export const PlaceKind = z.enum(["own", "computer", "share"]);
export type PlaceKind = z.infer<typeof PlaceKind>;

export const EffortView = z.object({ id: z.string(), name: z.string() });
export type EffortView = z.infer<typeof EffortView>;

export const ListedModel = z.object({
  permissions: z.array(Permission).nullable().optional(),
  id: z.string(),
  name: z.string(),
  engine: Engine,
  engine_name: z.string(),
  provider: z.string(),
  provider_name: z.string(),
  about: z.string().optional(),
  efforts: z.array(EffortView).optional(),
  usual_effort: z.string().nullable().optional(),
  speeds: z.array(Fast).optional(),
  shown: z.boolean(),
});
export type ListedModel = z.infer<typeof ListedModel>;

export const Place = z.object({
  kind: PlaceKind,
  name: z.string(),
  device: z.string().nullable().optional(),
  problem: z.string().nullable().optional(),
  models: z.array(ListedModel),
});
export type Place = z.infer<typeof Place>;

export const Group = z.object({ id: z.string(), name: z.string() });
export type Group = z.infer<typeof Group>;

export const Favorite = z.object({
  provider: z.string(),
  model: z.string(),
  engine: Engine,
  effort: z.string().nullable().optional(),
  fast: Fast,
});
export type Favorite = z.infer<typeof Favorite>;

export const Catalog = z.object({
  places: z.array(Place),
  groups: z.array(Group).optional(),
  favorites: z.array(Favorite).optional(),
  recents: z.array(Favorite).optional(),
});
export type Catalog = z.infer<typeof Catalog>;

export const JoinMachine = z.object({ machine: z.string() });
export type JoinMachine = z.infer<typeof JoinMachine>;

export const Joined = z.object({ code: z.string() });
export type Joined = z.infer<typeof Joined>;

export const Knock = z.object({ name: z.string().nullable().optional() });
export type Knock = z.infer<typeof Knock>;

export const Knocked = z.object({ number: z.string() });
export type Knocked = z.infer<typeof Knocked>;

export const KnockView = z.object({
  number: z.string(),
  name: z.string().nullable().optional(),
  since_ms: z.int().nonnegative(),
});
export type KnockView = z.infer<typeof KnockView>;

export const Chosen = z.object({
  pipeline: z.string(),
  step: z.string(),
  model: Model.nullable().optional(),
});
export type Chosen = z.infer<typeof Chosen>;

export const SkillText = z.object({ name: z.string(), text: z.string() });
export type SkillText = z.infer<typeof SkillText>;

export const Profile = z.object({ permission: Permission, model: Model.nullable().optional() });
export type Profile = z.infer<typeof Profile>;

export const Sessions = z.object({
  revision: z.int().nonnegative(),
  development: Profile,
  review: Profile,
  by: z.string().nullable().optional(),
});
export type Sessions = z.infer<typeof Sessions>;

export const ReviewPolicy = z.object({
  revision: z.int().nonnegative(),
  skill: z.string().nullable().optional(),
  enabled: z.boolean(),
  auto_merge: z.boolean(),
  by: z.string().nullable().optional(),
});
export type ReviewPolicy = z.infer<typeof ReviewPolicy>;

export const Running = z.object({ pipeline: z.string(), orders: z.int().nonnegative() });
export type Running = z.infer<typeof Running>;

export const Proposal = z.object({
  number: z.int().nonnegative(),
  url: z.string(),
  title: z.string(),
  at_ms: z.int().nonnegative(),
});
export type Proposal = z.infer<typeof Proposal>;

export const Workshop = z.object({
  sessions: Sessions.nullable().optional(),
  review: ReviewPolicy.nullable().optional(),
  commit: z.string().nullable().optional(),
  problem: z.string().nullable().optional(),
  pipelines: z.array(PipelineView),
  skills: z.array(SkillText),
  chosen: z.array(Chosen),
  running: z.array(Running),
  proposal: Proposal.nullable().optional(),
});
export type Workshop = z.infer<typeof Workshop>;

export const SavePipeline = z.object({
  commit: z.string().nullable().optional(),
  pipeline: PipelineView,
  skills: z.array(SkillText).optional(),
});
export type SavePipeline = z.infer<typeof SavePipeline>;
