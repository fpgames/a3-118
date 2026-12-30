import "./api/no-eval.ts";
import { render } from "preact";
import { createApi } from "./api/api.ts";
import { createLive, eventSource } from "./api/live.ts";
import { App } from "./pages/app.tsx";

const api = createApi((input, init) => fetch(input, init));
const live = createLive({
  api,
  listen: eventSource,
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
