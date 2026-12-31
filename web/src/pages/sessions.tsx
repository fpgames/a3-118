import { useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { MachineView, Permission, Profile, Sessions } from "../generated/protocol.ts";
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

const OPTIONS = [
  { id: "ask", name: "询问" },
  { id: "auto", name: "自动审批" },
  { id: "bypassPermissions", name: "完全访问" },
] as const;

const HELP: Record<Permission, string> = {
  ask: "需要权限时，Cindy 会停下来等你确认。",
  auto: "由 Cindy 自动审批，部分操作仍需你确认。",
  bypassPermissions: "会话可以直接使用接单电脑的本机权限。仅限工厂主人已允许完全访问的机器。",
};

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
  const change = (more: Partial<Profile>) => {
    setDraft({ ...draft, [role]: { ...profile, ...more } });
    setProblem("");
  };
  const changed = ROLES.filter(
    ({ id }) =>
      saved[id].permission !== draft[id].permission ||
      JSON.stringify(saved[id].model ?? null) !== JSON.stringify(draft[id].model ?? null),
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
        choose={(model) => {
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
        {profile.model && (
          <Small
            disabled={busy}
            onClick={() => {
              change({ model: null });
            }}
          >
            恢复机器默认
          </Small>
        )}
      </Field>
      <Field name="会话权限" hint={HELP[profile.permission]}>
        <Segments
          label="会话权限"
          options={OPTIONS}
          chosen={profile.permission}
          disabled={busy}
          choose={(permission) => {
            change({ permission });
          }}
        />
      </Field>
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
        <Big disabled={busy || changed.length === 0} onClick={() => void save()}>
          {full ? "确认完全访问并保存" : "保存"}
        </Big>
      </div>
    </Dialog>
  );
}
