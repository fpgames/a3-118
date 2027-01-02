import type { Engine, Fast, Favorite, Group, Model, Permission, Prompt } from "../generated/protocol.ts";

export interface Entry {
  readonly permissions?: readonly Permission[];
  readonly id: string;
  readonly name: string;
  readonly engine: Engine;
  readonly engineName: string | undefined;
  readonly provider: string;
  readonly providerName: string;
  readonly about: string;
  readonly efforts: readonly string[];
  readonly effortNames: Readonly<Record<string, string>>;
  readonly usualEffort: string | undefined;
  readonly speeds: readonly Fast[];
  readonly shown: boolean;
}

export type Listing =
  | {
      readonly kind: "open";
      readonly entries: readonly Entry[];
      readonly locations: readonly { readonly device: string; readonly name: string }[];
      readonly groups: readonly Group[];
    }
  | { readonly kind: "closed"; readonly reason: string };

export interface Preferences {
  readonly favorites: readonly Favorite[];
  readonly recents: readonly Favorite[];
}

export interface Runtime {
  readonly engine: Engine;
  readonly provider: string;
  readonly model: string;
  readonly device?: string;
}

export interface Worker {
  readonly session: string;
  readonly runtime: Runtime;
  readonly broken: boolean;
}

export interface Place {
  readonly permission?: Permission;
  readonly review?: boolean;
  readonly project: string;
  readonly branch: string;
}

export interface Session {
  readonly id: string;
  readonly revision: number;
}

export type HostRun =
  | { readonly kind: "working"; readonly queued?: boolean }
  | { readonly kind: "answered"; readonly message: string }
  | { readonly kind: "failed"; readonly reason: string };

export type Opened =
  | { readonly kind: "open"; readonly connection: string }
  | { readonly kind: "refused"; readonly status: number }
  | { readonly kind: "unreachable"; readonly reason: string };

export type Heard =
  | { readonly kind: "text"; readonly text: string; readonly cursor: number; readonly closed: boolean }
  | { readonly kind: "lost"; readonly reason: string };

export type Reply =
  | { readonly kind: "replied"; readonly status: number; readonly body: string }
  | { readonly kind: "unreachable"; readonly reason: string };

export type Saved =
  | { readonly kind: "saved"; readonly name: string; readonly bytes: number }
  | { readonly kind: "failed"; readonly reason: string };

export interface Upload {
  readonly url: string;
  readonly ticket: string;
  readonly field: string;
  readonly about: Readonly<Record<string, string>>;
}

export type Renewed = "leaving" | "asks" | "stays";

export interface Cindy {
  readonly server: () => Promise<string | null>;
  readonly computer: () => Promise<string | undefined>;
  readonly renews: () => Promise<boolean>;
  readonly renew: () => Promise<Renewed>;
  readonly open: (url: string) => Promise<Opened>;
  readonly read: (connection: string, cursor: number, waitMs: number) => Promise<Heard>;
  readonly close: (connection: string) => Promise<void>;
  readonly post: (url: string, body: string) => Promise<Reply>;
  readonly saveFile: (call: string, url: string, ticket: string, name: string) => Promise<Saved>;
  readonly uploadFile: (call: string, upload: Upload) => Promise<Reply>;
  readonly models: (device?: string) => Promise<Listing>;
  readonly preferences: () => Promise<Preferences>;
  readonly hasProject: (project: string) => Promise<boolean>;
  readonly cloneProject: (url: string, name: string) => Promise<string>;
  readonly hideProject: (project: string) => Promise<void>;
  readonly createSession: (
    requestKey: string,
    title: string,
    model?: Model,
    place?: Place,
  ) => Promise<Session>;
  readonly setModel: (session: Session, model: Model) => Promise<Session>;
  readonly runtimeOf: (session: string) => Promise<Runtime>;
  readonly workers: (session: string) => Promise<readonly Worker[]>;
  readonly isBusy: (session: string) => Promise<boolean>;
  readonly prompt: (session: string) => Promise<Prompt | undefined>;
  readonly getSession: (id: string) => Promise<Session>;
  readonly archive: (session: string) => Promise<void>;
  readonly send: (session: Session, requestKey: string, text: string) => Promise<string>;
  readonly steer: (session: string, requestKey: string, text: string) => Promise<void>;
  readonly getRun: (hostRun: string) => Promise<HostRun>;
  readonly cancel: (hostRun: string, requestKey: string) => Promise<void>;
  readonly readMessage: (session: string, message: string) => Promise<string>;
  readonly load: () => Promise<unknown>;
  readonly save: (value: Readonly<Record<string, unknown>>) => Promise<void>;
}

export class CindyError extends Error {
  readonly code: string;
  readonly retryable: boolean;

  constructor(code: string, message: string, retryable: boolean) {
    super(message);
    this.name = "CindyError";
    this.code = code;
    this.retryable = retryable;
  }
}
