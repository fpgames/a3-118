import "./api/no-eval.ts";
import { render } from "preact";
import { createApi } from "./api/api.ts";
import { createLive, eventSource } from "./api/live.ts";
import { App, type Room } from "./pages/app.tsx";

const send: typeof fetch = (input, init) => fetch(input, init);
const after = (ms: number, work: () => void): (() => void) => {
  const timer = setTimeout(work, ms);
  return () => {
    clearTimeout(timer);
  };
};
const open = (project: string): Room => {
  const api = createApi(send, project);
  return { api, live: createLive({ api, listen: eventSource(project), after }) };
};
const root = document.getElementById("root");
if (root) render(<App send={send} open={open} />, root);
