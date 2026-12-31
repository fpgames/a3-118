import { useEffect, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { ReviewPolicy } from "../generated/protocol.ts";
import { Big, Small } from "../parts/button.tsx";
import { Dialog } from "../parts/dialog.tsx";
import { Field } from "../parts/field.tsx";
import { Select } from "../parts/menu.tsx";

interface Settings {
  readonly api: Api;
  readonly saved: ReviewPolicy;
  readonly refresh: () => Promise<void>;
}

export function ReviewSettings(props: Settings) {
  const [open, setOpen] = useState(false);
  const { enabled, auto_merge: merge } = props.saved;
  const status = merge ? "已授权自动合并" : enabled ? "已开启" : "未开启";
  return (
    <>
      <Small
        onClick={() => {
          setOpen(true);
        }}
      >
        正式 PR 评审 · {status}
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

function Configure({ api, saved, refresh, close }: Settings & { readonly close: () => void }) {
  const [draft, setDraft] = useState(saved);
  const [skills, setSkills] = useState<readonly string[]>();
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let active = true;
    void api.skills().then((reply) => {
      if (!active) return;
      if (reply.kind === "ok") setSkills(reply.value);
      else setProblem(why(reply));
    });
    return () => {
      active = false;
    };
  }, [api]);
  const save = async () => {
    setBusy(true);
    const reply = await api.review(draft);
    if (reply.kind === "ok") {
      await refresh();
      close();
    } else {
      setProblem(why(reply));
      setBusy(false);
    }
  };
  const { enabled, skill, auto_merge: merge } = draft;
  const unchanged = enabled === saved.enabled && skill === saved.skill && merge === saved.auto_merge;
  const missing = enabled && (!skill || !skills?.includes(skill));
  return (
    <Dialog title="正式 PR 评审" onClose={close}>
      <p class="hint">
        只管本项目的新订单。原有验收全部通过、PR 转正后，独立会话开始评审，工厂把报告发到 PR。
      </p>
      <div class="checks">
        <label>
          <input
            type="checkbox"
            checked={enabled}
            onChange={(event) => {
              setDraft({ ...draft, enabled: event.currentTarget.checked, auto_merge: false });
            }}
          />
          开启独立评审
        </label>
      </div>
      <Field
        name="主线上的评审 Skill"
        hint={skills?.length === 0 ? "主线上还没有 Skill，请先在项目里添加。" : undefined}
      >
        <Select
          label="评审 Skill"
          disabled={!enabled || !skills?.length}
          options={(skills ?? []).map((name) => ({ id: name, name }))}
          chosen={skill ?? ""}
          choose={(name) => {
            setDraft({ ...draft, skill: name, auto_merge: false });
          }}
        />
      </Field>
      <div class="checks">
        <label>
          <input
            type="checkbox"
            disabled={!enabled || missing}
            checked={merge}
            onChange={(event) => {
              setDraft({ ...draft, auto_merge: event.currentTarget.checked });
            }}
          />
          授权工厂自动合并
        </label>
      </div>
      <p class="hint">
        只在独立评审、正式必需检查、审批和讨论全部符合要求时合并。更改设置会撤销旧订单尚未执行的自动合并授权。
      </p>
      {problem && (
        <p class="problem" role="alert">
          {problem}
        </p>
      )}
      <div class="dialog-foot">
        <Small onClick={close}>取消</Small>
        <Big disabled={busy || missing || unchanged} onClick={() => void save()}>
          {merge ? "保存并授权" : "保存"}
        </Big>
      </div>
    </Dialog>
  );
}
