import { cp, mkdir, rm } from "node:fs/promises";
import { join } from "node:path";
import { build, type Plugin } from "esbuild";

const here = import.meta.dirname;
const dist = join(here, "dist");

const LOCALES = new RegExp("locales/index\\.js$");
const oneLanguage: Plugin = {
  name: "one-language",
  setup: (bundle) => {
    bundle.onResolve({ filter: LOCALES }, ({ resolveDir }) => ({
      path: join(resolveDir, "../locales/en.js"),
    }));
  },
};

await rm(dist, { recursive: true, force: true });
await mkdir(dist, { recursive: true });
await build({
  entryPoints: { main: join(here, "src/main.tsx"), style: join(here, "style.css") },
  outdir: dist,
  bundle: true,
  format: "esm",
  target: ["chrome120", "safari17", "firefox121"],
  jsx: "automatic",
  jsxImportSource: "preact",
  external: ["/fonts/*"],
  minify: true,
  plugins: [oneLanguage],
  legalComments: "none",
});
await cp(join(here, "index.html"), join(dist, "index.html"));
await cp(join(here, "fonts"), join(dist, "fonts"), { recursive: true });
await cp(join(here, "../icon.png"), join(dist, "icon.png"));
console.log(`界面在 ${dist}`);
