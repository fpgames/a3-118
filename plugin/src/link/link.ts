import type {
  Catalog,
  HandedIn,
  Inputs,
  Offer,
  ProjectState,
  Prompt,
  Pushed,
  Question,
  Reply as Told,
  Tidy,
  ResultReply,
  RunResult,
  Tickets,
  Work,
} from "../generated/protocol.ts";

export const AWAY =
  "现在连不上工厂的 Server，多半是在更新，一两分钟就好。东西没有丢，这不算做不了。先等一分钟，再把这一步原样来一次；连上以后，从没做成的那一步接着做";

export type LinkState =
  | { readonly kind: "unset" }
  | { readonly kind: "connecting"; readonly server: string }
  | { readonly kind: "knocking"; readonly server: string; readonly number: string }
  | { readonly kind: "renewing"; readonly server: string }
  | {
      readonly kind: "online";
      readonly server: string;
      readonly machine: string;
      readonly minimum?: string | undefined;
    }
  | {
      readonly kind: "offline";
      readonly server: string;
      readonly reason: string;
      readonly minimum?: string | undefined;
    };

export type Delivery =
  { readonly kind: "taken" | "later" } | { readonly kind: "refused" | "incomplete"; readonly reason: string };

export interface Wanted {
  readonly id: string;
  readonly name: string;
  readonly url: string;
}

export interface Heard {
  readonly works: readonly Work[];
  readonly dropped: readonly string[];
  readonly looks: readonly string[];
  readonly replies: readonly Told[];
  readonly remarks: readonly Told[];
  readonly tidies: readonly Tidy[];
  readonly open?: readonly string[];
  readonly repos?: readonly Wanted[];
}

export type Answer<T> =
  { readonly ok: true; readonly value: T } | { readonly ok: false; readonly reason: string };

export interface Link {
  readonly state: () => LinkState;
  readonly ready: () => Promise<boolean>;
  readonly answerLimitBytes: () => number;
  readonly next: (waitMs: number) => Promise<Heard>;
  readonly submit: (run: string, result: RunResult) => Promise<Delivery>;
  readonly offer: (run: string, files: readonly Offer[]) => Promise<Answer<Tickets>>;
  readonly check: (run: string) => Promise<Answer<HandedIn>>;
  readonly inputs: (run: string) => Promise<Answer<Inputs>>;
  readonly attach: (run: string, session: string) => Promise<boolean>;
  readonly prompted: (run: string, prompt: Prompt | undefined) => Promise<boolean>;
  readonly question: (run: string, question: Question) => Promise<Answer<ResultReply>>;
  readonly heard: (run: string, number: number) => Promise<boolean>;
  readonly nudged: (run: string, number: number) => Promise<boolean>;
  readonly tidied: (run: string) => Promise<boolean>;
  readonly code: (run: string, call: string, session: string, ticket: string) => Promise<Answer<Pushed>>;
  readonly show: (look: string, catalog: Catalog) => Promise<boolean>;
  readonly prepared: (id: string, state: ProjectState) => Promise<boolean>;
}
