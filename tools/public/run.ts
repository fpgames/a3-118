import { readFileSync } from "node:fs";
import { finish, isMissing, projectFiles } from "../files.ts";
import { checkPublic } from "./check.ts";

const WORDS = "artifacts/private-words.txt";

function privateWords(): readonly string[] {
  try {
    const lines = readFileSync(WORDS, "utf8").split("\n");
    return lines.map((line) => line.trim()).filter((line) => line !== "");
  } catch (error) {
    if (!isMissing(error)) throw error;
    console.log(`没有 ${WORDS}，只查通用的规则`);
    return [];
  }
}

const words = privateWords();
finish("公开内容", checkPublic(projectFiles(), words));
