import type { Cindy, Entry, Listing, Runtime } from "../cindy/cindy.ts";
import type {
  Catalog,
  EffortView,
  Engine,
  Favorite,
  ListedModel,
  Model,
  Permission,
  Place,
} from "../generated/protocol.ts";

export type Shelf = Pick<Cindy, "models" | "preferences">;

const ENGINE_NAMES: Readonly<Record<Engine, string>> = {
  claude_code: "Claude Code",
  codex: "Codex",
  pi: "Pi",
  acp: "插件引擎",
};
const HERE = "这台电脑";
const SHARED = "share:";
const SIZE_LIMIT = 240_000;
const ENCODER = new TextEncoder();

const same = (entry: Entry, { engine, provider, model }: Pick<Model, "engine" | "provider" | "model">) =>
  entry.engine === engine && entry.provider === provider && entry.id === model;

function listed(entry: Entry): ListedModel {
  const { id, name, engine, provider, providerName, about, efforts, effortNames, usualEffort, speeds } =
    entry;
  const named = efforts.map((effort): EffortView => ({ id: effort, name: effortNames[effort] ?? effort }));
  return {
    id,
    name,
    engine,
    engine_name: entry.engineName ?? ENGINE_NAMES[engine],
    ...(entry.permissions ? { permissions: [...entry.permissions] } : {}),
    provider,
    provider_name: providerName,
    ...(about === "" ? {} : { about }),
    ...(named.length === 0 ? {} : { efforts: named }),
    ...(usualEffort === undefined ? {} : { usual_effort: usualEffort }),
    ...(speeds.length === 0 ? {} : { speeds: [...speeds] }),
    shown: entry.shown,
  };
}

const fitting = (catalog: Catalog): Catalog => {
  const size = ENCODER.encode(JSON.stringify(catalog)).length;
  if (size <= SIZE_LIMIT) return catalog;
  const slim = catalog.places.map((place) => ({
    ...place,
    models: place.models.filter(({ shown }) => shown).map((model) => ({ ...model, about: "" })),
  }));
  return { ...catalog, places: slim };
};

export async function collect(cindy: Shelf): Promise<Catalog> {
  const [own, liked] = await Promise.all([cindy.models(), cindy.preferences()]);
  if (own.kind === "closed")
    return { places: [{ kind: "own", name: HERE, problem: own.reason, models: [] }] };
  const others = own.locations.map(async ({ device, name }): Promise<Place> => {
    const kind = device.startsWith(SHARED) ? "share" : "computer";
    const found = await cindy.models(device);
    return found.kind === "open"
      ? { kind, name, device, models: found.entries.map(listed) }
      : { kind, name, device, problem: found.reason, models: [] };
  });
  const places: Place[] = [
    { kind: "own", name: HERE, models: own.entries.map(listed) },
    ...(await Promise.all(others)),
  ];
  const known = ({ provider, model, engine }: Favorite): boolean =>
    own.entries.some((entry) => same(entry, { engine, provider, model }));
  return fitting({
    places,
    groups: [...own.groups],
    favorites: liked.favorites.filter(known),
    recents: liked.recents.filter(known),
  });
}

export async function lacking(
  cindy: Shelf,
  model: Model,
  permission?: Permission | null,
): Promise<string | undefined> {
  const { device, group, source } = model;
  const found: Listing = await cindy.models(device ?? undefined);
  if (found.kind === "closed") return `看不到「${source}」：${found.reason}`;
  if (typeof group === "string")
    return found.groups.some(({ id }) => id === group) ? undefined : "没有这条智能路由";
  const entry = found.entries.find((one) => same(one, model));
  if (!entry) return `「${source}」里没有这个模型`;
  if (permission && entry.permissions && !entry.permissions.includes(permission))
    return "当前引擎和这台机器无法使用所选会话权限";
  const { effort, fast } = model;
  if (effort !== "" && entry.efforts.length > 0 && !entry.efforts.includes(effort))
    return `它不支持「${effort}」这一档`;
  return fast === "off" || entry.speeds.includes(fast) ? undefined : "它不支持 Fast";
}

export const matches = (used: Runtime, model: Model): boolean =>
  typeof model.group === "string" ||
  (used.engine === model.engine && used.provider === model.provider && used.model === model.model);

export async function nameOf(cindy: Shelf, used: Runtime, wanted?: Model | null): Promise<string> {
  if (wanted && matches(used, wanted) && typeof wanted.group !== "string") return wanted.name;
  const found = await cindy.models(used.device);
  const entry = found.kind === "open" ? found.entries.find((one) => same(one, used)) : undefined;
  return entry?.name ?? used.model;
}
