import { finish } from "../files.ts";
import { checkVersion } from "./check.ts";
import { changeSince, run } from "./git.ts";

const shallow = run("git", ["rev-parse", "--is-shallow-repository"]) === "true";
run("git", ["fetch", "--quiet", ...(shallow ? ["--depth=1"] : []), "origin", "main"]);
const main = run("git", ["rev-parse", "FETCH_HEAD"]);
const from = shallow ? main : run("git", ["merge-base", main, "HEAD"]);
finish("插件版本", checkVersion(changeSince(from, "HEAD")));
