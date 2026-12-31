import { spawnSync } from "node:child_process";

export interface Options {
  readonly env?: NodeJS.ProcessEnv;
  readonly timeout?: number;
  readonly input?: string;
  readonly out?: number;
  readonly stdin?: number;
}
export function run(command: string, args: readonly string[], options: Options = {}): string {
  const result = spawnSync(command, args, {
    timeout: options.timeout ?? 30_000,
    killSignal: "SIGKILL",
    encoding: "utf8",
    maxBuffer: 8 * 1024 * 1024,
    env: { ...process.env, ...options.env },
    stdio: [options.stdin ?? "pipe", options.out ?? "pipe", "pipe"],
    ...(options.input === undefined ? {} : { input: options.input }),
  });
  if (result.status !== 0) throw new Error(command + " " + (args[0] ?? "") + " 运行失败或超时");
  return options.out === undefined ? result.stdout.trim() : "";
}
export function parse(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    throw new Error("收到的数据无法读取");
  }
}
