import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import {
  Permission,
  type ListedModel,
  type MachineView,
  type Profile,
  type Sessions,
} from "../generated/protocol.ts";
import { permissionChoices, permissionHelp, routeName, routeOf } from "../model/permissions.ts";
import { Select } from "../parts/menu.tsx";
import { modelText } from "../model/factory.ts";
import { lookable } from "../model/shelf.ts";
import { Big, Small } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Field, Segments } from "../parts/field.tsx";
import { Models } from "./models.tsx";

const ROLES = [
  { id: "development", name: "开发" },
  { id: "review", name: "独立评审" },
] as const;
type Role = (typeof ROLES)[number]["id"];

interface Settings {
  readonly api: Api;
  readonly machines: readonly MachineView[];
  readonly saved: Sessions;
  readonly refresh: () => Promise<void>;
}

export function SessionSettings(props: Settings) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Small
        onClick={() => {
          setOpen(true);
        }}
      >
        会话设置
      </Small>
      {open && (
        <Configure
          {...props}
          close={() => {
            setOpen(false);
          }}
        />
      )}
    </>
  );
}

function Configure({ saved, api, machines, refresh, close }: Settings & { readonly close: () => void }) {
  const [draft, setDraft] = useState(saved);
  const [role, setRole] = useState<Role>("development");
  const [picking, setPicking] = useState(false);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const profile = draft[role];
  const online = lookable(machines);
  const [routes, setRoutes] = useState<Partial<Record<Role, ListedModel | undefined>>>({});
  const route = routes[role];
  const usual = role === "review" ? "ask" : "auto";
  const options = permissionChoices(usual, route);
  const onlineIds = online.map((m) => m.machine).join(",");
  useEffect(() => {
    const model = profile.model;
    if (!model || route || !onlineIds) return undefined;
    let left = false;
    const find = async () => {
      for (const id of onlineIds.split(",")) {
        const reply = await api.projectModels(id);
        if (left) return;
        const found = reply.kind === "ok" ? routeOf(reply.value, model) : undefined;
        if (found) {
          setRoutes((known) => ({ ...known, [role]: found }));
          return;
        }
      }
    };
    void find();
    return () => {
      left = true;
    };
  }, [api, onlineIds, profile.model, role, route]);
  const change = (more: Partial<Profile>) => {
    setDraft({ ...draft, [role]: { ...profile, ...more } });
    setProblem("");
  };
  const changed = ROLES.filter(
    ({ id }) =>
      saved[id].permission !== draft[id].permission ||
      JSON.stringify(saved[id].model ?? null) !== JSON.stringify(draft[id].model ?? null),
  );
  const invalid = changed.find(
    ({ id }) =>
      !permissionChoices(id === "review" ? "ask" : "auto", routes[id]).some(
        (option) => option.id === draft[id].permission,
      ),
  );
  const full = changed.some(({ id }) => draft[id].permission === "bypassPermissions");
  const save = async () => {
    setBusy(true);
    const reply = await api.sessions(draft);
    if (reply.kind === "ok") {
      await refresh();
      close();
    } else {
      setProblem(why(reply));
      setBusy(false);
    }
  };
  if (picking)
    return (
      <Models
        project
        api={api}
        machines={online}
        machine={online[0]?.machine ?? ""}
        chosen={profile.model}
        without="跟着机器的默认"
        choose={(model, version) => {
          setRoutes((known) => ({ ...known, [role]: version }));
          change({ model: model ?? null });
          return Promise.resolve(undefined);
        }}
        close={() => {
          setPicking(false);
        }}
      />
    );
  return (
    <Dialog title="会话设置" onClose={close}>
      <div class="field">
        <Segments label="会话类型" options={ROLES} chosen={role} choose={setRole} disabled={busy} />
      </div>
      <Field
        name="模型和思考强度"
        hint={
          role === "development"
            ? "步骤单独选过模型时，优先用步骤的设置。"
            : "不参与开发。评审只交报告，由工厂核对后发到 PR。"
        }
      >
        <button
          type="button"
          class="picked"
          disabled={busy || online.length === 0}
          onClick={() => {
            setPicking(true);
          }}
        >
          <b>{modelText(profile.model) ?? "跟着机器的默认"}</b>
          <small>{online.length === 0 ? "没有在线机器" : "选模型"}</small>
        </button>
        {profile.model && <p class="hint">{routeName(profile.model, route)}</p>}
        {profile.model && (
          <Small
            disabled={busy}
            onClick={() => {
              setRoutes((known) => ({ ...known, [role]: undefined }));
              change({ model: null });
            }}
          >
            恢复机器默认
          </Small>
        )}
      </Field>
      <Field name="会话权限" hint={permissionHelp(profile.permission, profile.model)}>
        <Select
          label="会话权限"
          options={options}
          chosen={profile.permission}
          disabled={busy}
          choose={(id) => {
            const selected = Permission.safeParse(id);
            if (selected.success) change({ permission: selected.data });
          }}
        />
      </Field>
      {route?.permissions?.length === 0 ? (
        <p class="hint">这台机器不支持指定权限，只能沿用工厂默认设置。</p>
      ) : profile.model?.engine === "claude_code" ? (
        <p class="hint">Claude Code 的「允许编辑」暂不支持由插件在新建会话时设置。</p>
      ) : profile.model?.engine === "acp" && route?.permissions == null ? (
        <p class="hint">此引擎未提供权限清单。下拉框列出插件能请求的权限，实际由 Cindy 核验。</p>
      ) : null}
      {invalid && (
        <p class="problem" role="alert">
          {invalid.name}的原权限不可用，请重新选择。
        </p>
      )}
      {profile.permission === "bypassPermissions" && !machines.some((m) => m.tuning.full_access) && (
        <p class="problem">还没有获准完全访问的机器。请工厂主人到「机器」里授权，否则订单会等待。</p>
      )}
      <p class="hint">新订单在项目里使用独立工作目录。已有会话和合并授权不变。</p>
      {changed.some(({ id }) => draft[id].permission !== (id === "review" ? "ask" : "auto")) && (
        <p class="hint">更改默认权限需要 0.14.0 或更新的插件。</p>
      )}
      {problem && (
        <p class="problem" role="alert">
          {problem}
        </p>
      )}
      <div class="dialog-foot">
        <Small onClick={close}>取消</Small>
        <Big disabled={busy || changed.length === 0 || invalid !== undefined} onClick={() => void save()}>
          {full ? "确认完全访问并保存" : "保存"}
        </Big>
      </div>
    </Dialog>
  );
}
