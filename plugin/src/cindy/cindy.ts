export interface Session {
  readonly id: string;
  readonly revision: number;
}

export type HostRun =
  | { readonly kind: "working" }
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

export interface Cindy {
  readonly server: () => Promise<string | null>;
  readonly open: (url: string) => Promise<Opened>;
  readonly read: (connection: string, cursor: number, waitMs: number) => Promise<Heard>;
  readonly close: (connection: string) => Promise<void>;
  readonly post: (url: string, body: string) => Promise<Reply>;
  readonly createSession: (requestKey: string, title: string) => Promise<Session>;
  readonly getSession: (id: string) => Promise<Session>;
  readonly send: (session: Session, requestKey: string, text: string) => Promise<string>;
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
