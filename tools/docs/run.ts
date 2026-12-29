import { existsSync } from "node:fs";
import { finish, projectFiles } from "../files.ts";
import { checkDocs } from "./check.ts";

finish("文档", checkDocs(projectFiles(), existsSync));
