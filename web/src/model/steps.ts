import type { InstallStep } from "../generated/protocol.ts";

export interface Named<T extends string> {
  readonly id: T;
  readonly name: string;
}

export type BeginStep = "machine" | "project" | "order";

export const INSTALL: readonly Named<InstallStep>[] = [
  { id: "code", name: "安装码" },
  { id: "app", name: "GitHub" },
  { id: "login", name: "主人" },
  { id: "digits", name: "验证码" },
  { id: "files", name: "存储" },
];

export const BEGIN: readonly Named<BeginStep>[] = [
  { id: "machine", name: "接电脑" },
  { id: "project", name: "加项目" },
  { id: "order", name: "下单" },
];

export function reached<T extends string>(
  steps: readonly Named<T>[],
  step: T,
  now: T,
  done?: readonly T[],
): "past" | "now" | "later" {
  if (done) return step === now ? "now" : done.includes(step) ? "past" : "later";
  const at = (wanted: T): number => {
    const index = steps.findIndex(({ id }) => id === wanted);
    return index < 0 ? steps.length : index;
  };
  if (at(step) === at(now)) return "now";
  return at(step) < at(now) ? "past" : "later";
}

export const begin = (machines: number): BeginStep => (machines === 0 ? "machine" : "project");
