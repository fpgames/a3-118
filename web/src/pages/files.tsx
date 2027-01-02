import { useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { FilesChoice, FilesForm, FilesView } from "../generated/protocol.ts";
import { Big } from "../parts/button.tsx";
import { Field, Segments } from "../parts/field.tsx";

const KINDS = [
  { id: "oss", name: "阿里云 OSS" },
  { id: "s3", name: "S3 和兼容的" },
] as const;
const EMPTY: FilesForm = {
  kind: "oss",
  endpoint: "",
  region: "",
  bucket: "",
  prefix: "a3-118/",
  key_id: "",
  key_secret: "",
};

export const place = ({ kind, bucket, prefix }: FilesView): string =>
  `${kind === "oss" ? "阿里云 OSS" : "S3"} · ${bucket}/${prefix}`;

interface FilesProps {
  readonly api: Api;
  readonly earlier: FilesView | undefined;
  readonly later: string;
  readonly done: () => void;
  readonly skip: () => void;
}

export function Files({ api, earlier, later, done, skip }: FilesProps) {
  const [form, setForm] = useState<FilesForm | undefined>(earlier ? undefined : EMPTY);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const send = async (choice: FilesChoice): Promise<void> => {
    setBusy(true);
    setProblem("");
    const answer = await api.files(choice);
    setBusy(false);
    if (answer.kind === "ok") done();
    else setProblem(why(answer));
  };
  const text = (name: Exclude<keyof FilesForm, "kind">, label: string, example: string, secret = false) => (
    <Field name={label}>
      <input
        {...(secret ? { type: "password" as const } : { type: "text" as const })}
        autocomplete="off"
        aria-label={label}
        placeholder={example}
        value={form?.[name] ?? ""}
        onInput={(event) => {
          if (form) setForm({ ...form, [name]: event.currentTarget.value.trim() });
        }}
      />
    </Field>
  );
  return (
    <div class="bind">
      {earlier && !form && (
        <>
          <Big disabled={busy} onClick={() => void send({ kind: "earlier" })}>
            {busy ? "正在连…" : `用 ${earlier.bucket}`}
          </Big>
          <p class="hint">{place(earlier)}，这个工厂以前用过它。</p>
        </>
      )}
      {form && (
        <>
          <Segments
            label="存储的种类"
            options={KINDS}
            chosen={form.kind === "s3" ? "s3" : "oss"}
            choose={(kind) => {
              setForm({ ...form, kind });
            }}
          />
          <div class="two">
            {text("region", "地域", form.kind === "oss" ? "cn-hangzhou" : "us-east-1")}
            {text("bucket", "桶", "my-bucket")}
            {text("key_id", "密钥 ID", "")}
            {text("key_secret", "密钥", "", true)}
            {text("prefix", "放在哪个目录", "a3-118/")}
            {text("endpoint", "地址，一般不用填", "https://")}
          </div>
          <Big
            disabled={busy || [form.region, form.bucket, form.key_id, form.key_secret].includes("")}
            onClick={() => void send({ kind: "given", files: form })}
          >
            {busy ? "正在连…" : "连上"}
          </Big>
        </>
      )}
      {problem !== "" && <p class="problem">{problem}</p>}
      <div class="quiet">
        {earlier && (
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              setProblem("");
              setForm(form ? undefined : EMPTY);
            }}
          >
            {form ? `还是用 ${earlier.bucket}` : "填另一个"}
          </button>
        )}
        <button type="button" disabled={busy} onClick={skip}>
          {later}
        </button>
      </div>
    </div>
  );
}
