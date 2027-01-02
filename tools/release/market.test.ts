import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "vitest";
import { filesIn, shelf } from "./market.ts";

test("市场里有一份清单，插件自己的文件原样放进去，多一个标记说明它会自动更新", () => {
  const room = mkdtempSync(join(tmpdir(), "a3-118-market-"));
  try {
    mkdirSync(join(room, "assets"));
    writeFileSync(join(room, "ghost.json"), '{"id":"a3-118"}');
    writeFileSync(join(room, "assets", "icon.png"), Buffer.from([137, 80, 0, 255]));
    const shelved = new Map(shelf("a3-118", filesIn(room)).map(({ path, content }) => [path, content]));
    expect([...shelved.keys()].toSorted()).toEqual([
      ".agents/plugins/marketplace.json",
      "plugins/a3-118/assets/icon.png",
      "plugins/a3-118/ghost.json",
      "plugins/a3-118/market.json",
    ]);
    expect(JSON.parse(String(shelved.get(".agents/plugins/marketplace.json")))).toEqual({
      name: "a3-118",
      plugins: [{ name: "a3-118", source: "plugins/a3-118" }],
    });
    expect(shelved.get("plugins/a3-118/assets/icon.png")).toEqual(Buffer.from([137, 80, 0, 255]));
  } finally {
    rmSync(room, { recursive: true, force: true });
  }
});
