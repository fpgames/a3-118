import { expect, test } from "vitest";
import { permissionChoices, permissionHelp, routeName, routeOf } from "../src/model/permissions.ts";
import type { Catalog, Engine, ListedModel, Place } from "../src/generated/protocol.ts";
import {
  ALL,
  LIKED,
  RECENT,
  begin,
  current,
  items,
  modelOf,
  picked,
  rails,
  sections,
  settle,
  type Item,
} from "../src/model/shelf.ts";

const listed = (id: string, name: string, engine: Engine, more: Partial<ListedModel> = {}): ListedModel => ({
  id,
  name,
  engine,
  engine_name: engine,
  provider: "team",
  provider_name: "团队共用",
  efforts: ["low", "high"].map((one) => ({ id: one, name: one })),
  usual_effort: "low",
  shown: true,
  ...more,
});
const place = (
  kind: Place["kind"],
  name: string,
  models: ListedModel[],
  more: Partial<Place> = {},
): Place => ({
  kind,
  name,
  models,
  ...more,
});
const key = { provider: "key", provider_name: "自己的密钥" };
const CATALOG: Catalog = {
  places: [
    place("own", "这台电脑", [
      listed("north", "North", "codex"),
      listed("north-pi", "North", "pi", { efforts: [], speeds: ["on"], about: "想得久" }),
      listed("old", "Old", "pi", { shown: false }),
      listed("coast", "Coast", "codex", key),
    ]),
    place("computer", "画室", [], { device: "d-1" }),
    place("computer", "客厅", [], { device: "d-2", problem: "不在线" }),
    place("share", "小林分享", [listed("north", "North", "codex")], { device: "share:1" }),
  ],
  favorites: [{ provider: "team", model: "north-pi", engine: "pi", fast: "on" }],
  recents: [
    { provider: "key", model: "coast", engine: "codex", effort: "high", fast: "off" },
    { provider: "team", model: "north", engine: "codex", fast: "off" },
  ],
};
const all = items(CATALOG);
const names = (list: readonly Item[]): readonly string[] =>
  list.map(({ name, source }) => `${name}@${source}`);
const find = (name: string): Item => {
  const item = all.find((one) => `${one.name}@${one.source}` === name);
  if (!item) throw new Error(`没有 ${name}`);
  return item;
};

test("同一个来源的同名模型合成一行，不同来源的分开", () => {
  expect(names(all)).toEqual(["North@团队共用", "Old@团队共用", "Coast@自己的密钥", "North@小林分享"]);
  expect(find("North@团队共用").engines.map(({ id }) => id)).toEqual(["north", "north-pi"]);
  expect(find("North@团队共用").about).toBe("想得久");
});

test("左边的分类和数目对得上，藏起来的不算", () => {
  const tabs = rails(CATALOG, all).flatMap((rail) => rail.tabs.map(({ name, count }) => `${name} ${count}`));
  expect(tabs).toEqual([
    "全部 3",
    "收藏 1",
    "最近用过 2",
    "团队共用 1",
    "自己的密钥 1",
    "小林分享 1",
    "画室 0",
    "客厅 0",
  ]);
  expect(names(picked(all, CATALOG.recents))).toEqual(["Coast@自己的密钥", "North@团队共用"]);
});

test("搜得到藏起来的，点到空的来源会说为什么空", () => {
  const titles = (tab: string, search = "") =>
    sections(CATALOG, all, tab, search).map(({ title, items: inside, problem }) => [
      title,
      inside.length,
      problem,
    ]);
  expect(titles(ALL)).toEqual([
    ["团队共用", 1, undefined],
    ["自己的密钥", 1, undefined],
    ["小林分享", 1, undefined],
  ]);
  expect(titles(ALL, " OLD ")).toEqual([["团队共用", 1, undefined]]);
  expect(titles(ALL, "north 小林")).toEqual([["小林分享", 1, undefined]]);
  expect(titles(ALL, "没有这个")).toEqual([]);
  expect(titles("place:d-1")[0]?.[2]).toContain("没有可以借给别的电脑用的来源");
  expect(titles("place:d-2")).toEqual([["客厅", 0, "不在线"]]);
  expect(titles(LIKED)).toEqual([["", 1, undefined]]);
  expect(titles(RECENT, "coast")).toEqual([["", 1, undefined]]);
});

test("换引擎时，推理强度和 Fast 跟着能用的走", () => {
  const first = begin(find("North@团队共用"));
  expect(first).toMatchObject({ engine: "codex", effort: "low", fast: "off" });
  const high = settle({ ...first, effort: "high" });
  expect(settle({ ...high, engine: "pi" })).toMatchObject({ engine: "pi", effort: "", fast: "off" });
  expect(settle({ ...high, fast: "on" }).fast).toBe("off");
  expect(settle({ ...high, engine: "pi", fast: "on" }).fast).toBe("on");
  expect(begin(find("North@团队共用"), CATALOG.favorites?.[0])).toMatchObject({ engine: "pi", fast: "on" });
  expect(begin(find("Coast@自己的密钥"), CATALOG.recents?.[0])).toMatchObject({ effort: "high" });
});

test("选好的记得住是哪个来源的，再打开还是它", () => {
  const shared = modelOf(begin(find("North@小林分享")));
  expect(shared).toEqual({
    engine: "codex",
    provider: "team",
    model: "north",
    effort: "low",
    fast: "off",
    device: "share:1",
    name: "North",
    source: "小林分享",
  });
  expect(current(all, shared)?.item).toBe(find("North@小林分享"));
  const own = modelOf(settle({ ...begin(find("North@团队共用")), engine: "pi" }));
  expect(own).toMatchObject({ model: "north-pi", engine: "pi" });
  expect(own).not.toHaveProperty("device");
  expect(current(all, own)).toMatchObject({ engine: "pi", item: { source: "团队共用" } });
  expect(own && current(all, { ...own, model: "早没了" })).toBeUndefined();
  expect(current(all, null)).toBeUndefined();
});

test("权限按来源、供应商、模型和引擎匹配，同名模型不会串用权限", () => {
  const choice = modelOf(begin(find("North@团队共用")));
  if (!choice) throw new Error("没选到模型");
  const own = listed(choice.model, choice.name, "codex", { permissions: ["ask", "auto"] });
  const other = { ...own, permissions: ["ask"] } satisfies ListedModel;
  const catalog = {
    places: [
      place("own", "这里", [
        { ...other, provider: "second" },
        { ...other, id: "other" },
        { ...other, engine: "pi" },
        own,
      ]),
      place("share", "别处", [other], { device: "share:1" }),
    ],
  };
  const route = routeOf(catalog, choice);
  expect(permissionChoices("auto", route).map((item) => item.id)).toEqual(["ask", "auto"]);
  for (const one of [
    { provider: "second" },
    { model: "other" },
    { engine: "pi" },
    { device: "share:1" },
  ] as const) {
    const next = routeOf(catalog, { ...choice, ...one });
    expect(permissionChoices("auto", next).map((item) => item.id)).toEqual(["ask"]);
  }
  expect(routeName(choice, route)).toContain("团队共用");
  expect(permissionHelp("ask", choice)).toContain("Codex");
  expect(permissionHelp("ask", { ...choice, engine: "pi" })).toContain("Pi");
});

test("主机不提供权限选择时沿用各自原有设置，不自动提升", () => {
  const route = listed("north", "North", "codex", { permissions: [] });
  expect(permissionChoices("auto", route).map((one) => one.id)).toEqual(["auto"]);
  expect(permissionChoices("ask", route).map((one) => one.id)).toEqual(["ask"]);
});
