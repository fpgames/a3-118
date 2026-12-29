import { finish, projectFiles } from "../files.ts";
import { checkComments } from "./check.ts";

finish("代码注释", checkComments(projectFiles()));
