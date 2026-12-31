import { z } from "zod";
import { CindyError, type Cindy } from "../cindy/cindy.ts";
import type { ProjectState } from "../generated/protocol.ts";
import type { Wanted } from "../link/link.ts";

export const Home = z.object({ url: z.string(), project: z.string() });
export type Home = z.infer<typeof Home>;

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

export type Homes = Readonly<Record<string, Home>>;

export interface Told {
  readonly id: string;
  readonly state: ProjectState;
}

export interface Projects {
  readonly want: (wanted: readonly Wanted[]) => void;
  readonly step: (homes: Homes) => Promise<{ readonly save?: Homes; readonly tell: readonly Told[] }>;
  readonly directory: (id: string | undefined) => string | undefined;
  readonly busy: () => boolean;
}

export function createProjects(needs: ProjectNeeds): Projects {
  const projects = new Map<string, { readonly project: Project; readonly url: string }>();
  let listed = false;

  const adopt = (homes: Homes): Homes => {
    const places = [...projects].flatMap(([id, { url }]) => {
      const home = homes[id] ?? Object.values(homes).find((one) => one.url === url);
      return home === undefined ? [] : [[id, home] as const];
    });
    return Object.fromEntries(places);
  };

  const clear = async (homes: Homes, kept: Homes): Promise<void> => {
    const used = new Set(Object.values(kept).map(({ project }) => project));
    for (const { project } of Object.values(homes)) {
      if (used.has(project)) continue;
      await needs.cindy.hideProject(project).catch((error: unknown) => {
        console.error("用不到的项目没能移走", error);
      });
    }
  };

  return {
    busy: () => [...projects.values()].some(({ project }) => project.busy()),
    directory: (id) => {
      const one = id === undefined ? [...projects.values()].at(0) : projects.get(id);
      return one?.project.directory();
    },
    want: (wanted) => {
      listed = true;
      for (const id of [...projects.keys()]) if (!wanted.some((one) => one.id === id)) projects.delete(id);
      for (const one of wanted) {
        const project = projects.get(one.id)?.project ?? createProject(needs);
        project.want(one);
        projects.set(one.id, { project, url: one.url });
      }
    },
    step: async (homes) => {
      if (!listed) return { tell: [] };
      let kept = adopt(homes);
      const tell: Told[] = [];
      for (const [id, { project }] of projects) {
        const { save, tell: state } = project.step(kept[id]);
        if (save) kept = { ...kept, [id]: save };
        if (state) tell.push({ id, state });
      }
      await clear(homes, kept);
      return JSON.stringify(kept) === JSON.stringify(homes) ? { tell } : { save: kept, tell };
    },
  };
}
