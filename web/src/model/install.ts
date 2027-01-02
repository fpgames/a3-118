import type { InstallStep } from "../generated/protocol.ts";

export const STEPS: readonly { readonly id: InstallStep; readonly name: string }[] = [
  { id: "code", name: "安装码" },
  { id: "app", name: "GitHub" },
  { id: "login", name: "主人" },
  { id: "digits", name: "验证码" },
  { id: "files", name: "存储" },
];

export function reached(step: InstallStep, now: InstallStep): "past" | "now" | "later" {
  const at = (wanted: InstallStep): number => {
    const index = STEPS.findIndex(({ id }) => id === wanted);
    return index < 0 ? STEPS.length : index;
  };
  if (at(step) === at(now)) return "now";
  return at(step) < at(now) ? "past" : "later";
}
