import { z } from "zod";
import { CindyError, type Cindy } from "../cindy/cindy.ts";
import type { ProjectState } from "../generated/protocol.ts";

export const Home = z.object({ url: z.string(), project: z.string() });
export type Home = z.infer<typeof Home>;

interface Wanted {
  readonly url: string;
  readonly name: string;
}

type Outcome = { readonly home: Home } | { readonly url: string; readonly reason: string };

export interface Progress {
  readonly save?: Home;
  readonly tell?: ProjectState;
}

export interface Project {
  readonly want: (wanted: Wanted) => void;
  readonly step: (saved: Home | undefined) => Progress;
  readonly directory: () => string | undefined;
  readonly busy: () => boolean;
}

const FIRST_WAIT_MS = 5_000;
const LONGEST_WAIT_MS = 5 * 60_000;

export interface ProjectNeeds {
  readonly cindy: Pick<Cindy, "hasProject" | "cloneProject" | "hideProject">;
  readonly nowMs: () => number;
}

export function createProject({ cindy, nowMs }: ProjectNeeds): Project {
  let wanted: Wanted | undefined;
  let current: Home | undefined;
  let outcome: Outcome | undefined;
  let busy = false;
  let told = false;
  let failures = 0;
  let retryAtMs = 0;

  const attempt = async ({ url, name }: Wanted, saved: Home | undefined): Promise<Outcome> => {
    try {
      if (saved?.url === url && (await cindy.hasProject(saved.project))) return { home: saved };
      if (saved && saved.url !== url) await cindy.hideProject(saved.project);
      return { home: { url, project: await cindy.cloneProject(url, `${name}-factory`) } };
    } catch (error) {
      return { url, reason: error instanceof CindyError ? error.message : String(error) };
    }
  };

  const collect = (goal: Wanted): Progress | undefined => {
    const result = outcome;
    outcome = undefined;
    if (!result) return undefined;
    if ("home" in result) {
      if (result.home.url !== goal.url) return { save: result.home };
      current = result.home;
      failures = 0;
      told = true;
      return { save: current, tell: { kind: "ready" } };
    }
    retryAtMs = nowMs() + Math.min(LONGEST_WAIT_MS, FIRST_WAIT_MS * 2 ** Math.min(failures, 10));
    failures += 1;
    return result.url === goal.url ? { tell: { kind: "broken", reason: result.reason } } : undefined;
  };

  return {
    busy: () => wanted !== undefined && current?.url !== wanted.url,
    directory: () => (current?.url === wanted?.url ? current?.project : undefined),
    want: (next) => {
      if (next.url !== wanted?.url) retryAtMs = 0;
      wanted = next;
      told = false;
    },
    step: (saved) => {
      if (!wanted) return {};
      const settled = collect(wanted);
      if (settled) return settled;
      if (current?.url === wanted.url) {
        if (told) return {};
        told = true;
        return { tell: { kind: "ready" } };
      }
      if (busy || nowMs() < retryAtMs) return {};
      busy = true;
      void attempt(wanted, saved).then((result) => {
        outcome = result;
        busy = false;
      });
      if (told) return {};
      told = true;
      return { tell: { kind: "preparing" } };
    },
  };
}
