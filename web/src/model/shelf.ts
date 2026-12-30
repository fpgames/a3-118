import type {
  Catalog,
  Engine,
  Fast,
  Favorite,
  ListedModel,
  MachineView,
  Model,
  Place,
} from "../generated/protocol.ts";

export interface Item {
  readonly key: string;
  readonly name: string;
  readonly about: string;
  readonly place: Place;
  readonly provider: string;
  readonly source: string;
  readonly shown: boolean;
  readonly engines: readonly ListedModel[];
}

export interface Section {
  readonly key: string;
  readonly title: string;
  readonly problem?: string;
  readonly items: readonly Item[];
}

export interface Tab {
  readonly key: string;
  readonly name: string;
  readonly count: number;
}

export interface Rail {
  readonly title: string;
  readonly tabs: readonly Tab[];
}

export interface Choice {
  readonly item: Item;
  readonly engine: Engine;
  readonly effort: string;
  readonly fast: Fast;
}

export const ALL = "all";
export const LIKED = "liked";
export const RECENT = "recent";
const NOTHING_SHARED = "没有可以借给别的电脑用的来源";

const where = (place: Place): string => place.device ?? "here";

export function items(catalog: Catalog): readonly Item[] {
  const found = new Map<string, Item>();
  for (const place of catalog.places) {
    for (const model of place.models) {
      const key = [where(place), model.provider, model.name].join("\n");
      const known = found.get(key);
      const said = known?.about ?? "";
      const source = place.kind === "own" ? model.provider_name : place.name;
      found.set(key, {
        key,
        name: model.name,
        about: said === "" ? (model.about ?? "") : said,
        place,
        provider: model.provider,
        source,
        shown: known?.shown === true || model.shown,
        engines: [...(known?.engines ?? []), model],
      });
    }
  }
  return [...found.values()];
}

const holds = ({ place, engines }: Item, liked: Favorite): boolean =>
  place.kind === "own" &&
  engines.some(({ id, provider }) => id === liked.model && provider === liked.provider);

export function picked(all: readonly Item[], liked: readonly Favorite[] | undefined): readonly Item[] {
  const found = (liked ?? []).flatMap((one) => all.find((item) => holds(item, one)) ?? []);
  return [...new Set(found)];
}

export function rails(catalog: Catalog, all: readonly Item[]): readonly Rail[] {
  const shown = all.filter((item) => item.shown);
  const own = Map.groupBy(
    shown.filter(({ place }) => place.kind === "own"),
    (item) => item.provider,
  );
  const providers = [...own].map(([id, group]) => ({
    key: `provider:${id}`,
    name: group[0]?.source ?? id,
    count: group.length,
  }));
  const places = (kind: Place["kind"]): readonly Tab[] =>
    catalog.places
      .filter((place) => place.kind === kind)
      .map((place) => ({
        key: `place:${where(place)}`,
        name: place.name,
        count: shown.filter((item) => item.place === place).length,
      }));
  const mine = [
    { key: ALL, name: "全部", count: shown.length },
    { key: LIKED, name: "收藏", count: picked(all, catalog.favorites).length },
    { key: RECENT, name: "最近用过", count: picked(all, catalog.recents).length },
  ];
  return [
    { title: "", tabs: mine },
    { title: "这台电脑的供应商", tabs: providers },
    { title: "别人分享的", tabs: places("share") },
    { title: "别的电脑", tabs: places("computer") },
  ].filter((rail) => rail.tabs.length > 0);
}

export function sections(
  catalog: Catalog,
  all: readonly Item[],
  tab: string,
  search: string,
): readonly Section[] {
  const words = search.trim().toLowerCase().split(/\s+/u);
  const fits = ({ name, source, engines }: Item): boolean => {
    const text = [name, source, ...engines.map(({ id }) => id)].join(" ").toLowerCase();
    return words.every((word) => text.includes(word));
  };
  const visible = all.filter((item) => (item.shown || search.trim() !== "") && fits(item));
  if (tab === LIKED || tab === RECENT) {
    const chosen = picked(all, tab === LIKED ? catalog.favorites : catalog.recents).filter(fits);
    return chosen.length === 0 ? [] : [{ key: tab, title: "", items: chosen }];
  }
  const groups = catalog.places.flatMap((place): readonly Section[] => {
    const inside = visible.filter((item) => item.place === place);
    if (place.kind !== "own") {
      const problem = place.problem ?? (place.models.length === 0 ? NOTHING_SHARED : undefined);
      const section = { key: `place:${where(place)}`, title: place.name, items: inside };
      return [problem === undefined ? section : { ...section, problem }];
    }
    const own = [...Map.groupBy(inside, (item) => item.provider)].map(([id, group]) => ({
      key: `provider:${id}`,
      title: group[0]?.source ?? id,
      items: group,
    }));
    return typeof place.problem === "string"
      ? [{ key: "place:here", title: place.name, problem: place.problem, items: [] }]
      : own;
  });
  const wanted = groups.filter(({ key }) => tab === ALL || key === tab);
  return wanted.filter(({ items: inside }) => inside.length > 0 || (tab !== ALL && search.trim() === ""));
}

export const versionOf = ({ item, engine }: Pick<Choice, "item" | "engine">): ListedModel | undefined =>
  item.engines.find((one) => one.engine === engine) ?? item.engines[0];

export function begin(item: Item, liked?: Favorite): Choice {
  const engine = item.engines.find((one) => one.engine === liked?.engine) ?? item.engines[0];
  const choice = { item, engine: engine?.engine ?? "pi", effort: "", fast: "off" } as const;
  const wanted = liked?.effort ?? engine?.usual_effort ?? "";
  return settle({ ...choice, effort: wanted, fast: liked?.fast ?? "off" });
}

export function settle(choice: Choice): Choice {
  const version = versionOf(choice);
  const efforts = (version?.efforts ?? []).map(({ id }) => id);
  const wished = [choice.effort, version?.usual_effort].find((one) => one != null && efforts.includes(one));
  const effort = wished ?? efforts[0] ?? "";
  const speeds: readonly Fast[] = ["off", ...(version?.speeds ?? [])];
  const fast = speeds.includes(choice.fast) ? choice.fast : "off";
  return { ...choice, engine: version?.engine ?? choice.engine, effort, fast };
}

export function modelOf(choice: Choice): Model | undefined {
  const version = versionOf(choice);
  if (!version) return undefined;
  const { item, effort, fast } = choice;
  const device = typeof item.place.device === "string" ? { device: item.place.device } : {};
  return {
    engine: version.engine,
    provider: version.provider,
    model: version.id,
    effort,
    fast,
    ...device,
    name: item.name,
    source: item.source,
  };
}

export function current(all: readonly Item[], model: Model | null | undefined): Choice | undefined {
  if (!model) return undefined;
  const item = all.find(
    ({ place, engines }) =>
      (place.device ?? undefined) === (model.device ?? undefined) &&
      engines.some(
        (one) => one.engine === model.engine && one.provider === model.provider && one.id === model.model,
      ),
  );
  return item && settle({ item, engine: model.engine, effort: model.effort, fast: model.fast });
}

export const lookable = (machines: readonly MachineView[]): readonly MachineView[] =>
  machines.filter((machine) => machine.online);
