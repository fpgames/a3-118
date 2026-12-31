import { createContext } from "preact";
import { useContext } from "preact/hooks";

const Project = createContext("");

export const InProject = Project.Provider;

export const within = (project: string, path: string): string =>
  project === "" ? path : `/r/${project}${path === "/" ? "" : path}`;

export function useHere(): (path: string) => string {
  const project = useContext(Project);
  return (path) => within(project, path);
}
