import { cp, mkdir, rm } from "node:fs/promises";
import { join } from "node:path";
import { build } from "esbuild";

const here = import.meta.dirname;
const dist = join(here, "dist");

await rm(dist, { recursive: true, force: true });
await mkdir(join(dist, "assets"), { recursive: true });
await build({
  entryPoints: { main: join(here, "src/main.ts"), settings: join(here, "src/settings/settings.ts") },
  outdir: dist,
  bundle: true,
  format: "iife",
  target: "chrome140",
  minify: true,
  legalComments: "none",
});
for (const file of ["ghost.json", "settings.html", "settings.css"])
  await cp(join(here, file), join(dist, file));
await cp(join(here, "../icon.png"), join(dist, "assets/icon.png"));
console.log(`插件在 ${dist}`);
