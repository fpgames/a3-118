import type { ComponentChildren } from "preact";

export interface Parts {
  readonly body: ComponentChildren;
  readonly act?: ComponentChildren;
  readonly aside?: ComponentChildren;
  readonly busy?: boolean;
}

export type Frame = (parts: Parts) => ComponentChildren;
