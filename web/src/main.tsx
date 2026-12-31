import "./api/no-eval.ts";
import { render } from "preact";
import { createApi } from "./api/api.ts";
import { createLive, eventSource } from "./api/live.ts";
import { App } from "./pages/app.tsx";

const send: typeof fetch = (input, init) => fetch(input, init);
const projects = await createApi(send).projects();
const several = projects.kind === "ok" && projects.value.length > 1 ? projects.value : [];
const project = several.at(0)?.repo;
const api = createApi(send, project);
const live = createLive({
  api,
  listen: eventSource(project),
  after: (ms, work) => {
    const timer = setTimeout(work, ms);
    return () => {
      clearTimeout(timer);
    };
  },
});
const root = document.getElementById("root");
if (root) render(<App api={api} live={live} />, root);
void live.start();
