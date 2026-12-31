import {
  Permission,
  type Catalog,
  type Engine,
  type ListedModel,
  type Model,
} from "../generated/protocol.ts";

const NAMES: Record<Permission, string> = {
  ask: "默认权限",
  auto: "自动审批",
  bypassPermissions: "完全访问",
};

const ENGINES: Record<Engine, string> = {
  claude_code: "Claude Code",
  codex: "Codex",
  pi: "Pi",
  acp: "插件引擎",
};

export function routeOf(catalog: Catalog, model: Model): ListedModel | undefined {
  const place = catalog.places.find((item) => (item.device ?? null) === (model.device ?? null));
  return place?.models.find(
    (item) => item.engine === model.engine && item.provider === model.provider && item.id === model.model,
  );
}

export function routeName(model: Model, route?: ListedModel): string {
  const names = [
    model.source,
    route?.provider_name ?? model.provider,
    route?.engine_name ?? ENGINES[model.engine],
  ];
  return [...new Set(names.filter(Boolean))].join(" · ");
}

export function permissionChoices(usual: Permission, route?: ListedModel) {
  const reported = route?.permissions;
  const modes = reported?.length === 0 ? [usual] : (reported ?? Permission.options);
  return Permission.options.filter((id) => modes.includes(id)).map((id) => ({ id, name: NAMES[id] }));
}

export function permissionHelp(mode: Permission, model?: Model | null): string {
  if (mode === "bypassPermissions")
    return "会话可访问工作区外文件并联网执行命令。仅限工厂主人明确允许的机器。";
  if (model?.engine === "pi")
    return mode === "ask"
      ? "Pi 直接读取文件，写文件、执行命令和调用工具时会询问。"
      : "Pi 自动处理工作区内的写入和安全命令，其他操作可能需要你确认。";
  if (model?.engine === "codex")
    return mode === "ask"
      ? "Codex 可读写工作区，需要更多权限时会询问。"
      : "Codex 在工作区内自动执行，高风险操作可能被拒绝或需要你确认。";
  return mode === "ask" ? "需要权限时，Cindy 会停下来等你确认。" : "由 Cindy 自动审批，部分操作仍需你确认。";
}
