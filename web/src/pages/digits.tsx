import { useEffect, useRef, useState } from "preact/hooks";
import { why, type Api } from "../api/api.ts";
import type { Binding } from "../generated/protocol.ts";
import { Big } from "../parts/button.tsx";
import { Copy } from "../parts/copy.tsx";
import { Field } from "../parts/field.tsx";
import type { Frame } from "../parts/frame.ts";
import { useTouch } from "../parts/hooks.ts";
import { Qr } from "../parts/qr.tsx";

const LENGTH = 6;

interface SixProps {
  readonly name: string;
  readonly value: string;
  readonly flaw?: string | undefined;
  readonly eager?: boolean;
  readonly change: (value: string) => void;
  readonly enter: () => void;
}

export const isSix = (code: string): boolean => code.length === LENGTH;

export function Six({ name, value, flaw, eager = false, change, enter }: SixProps) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (eager) input.current?.focus();
  }, []);
  return (
    <Field name={name} flaw={flaw}>
      <div class="cells">
        {Array.from({ length: LENGTH }, (_, at) => (
          <i key={at} class={at === Math.min(value.length, LENGTH - 1) ? "next" : ""} aria-hidden>
            {value[at]}
          </i>
        ))}
        <input
          ref={input}
          type="text"
          inputMode="numeric"
          autocomplete="one-time-code"
          aria-label={name}
          value={value}
          onInput={(event) => {
            const digits = event.currentTarget.value.replace(/\D/gu, "").slice(0, LENGTH);
            event.currentTarget.value = digits;
            change(digits);
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && isSix(value)) enter();
          }}
        />
      </div>
    </Field>
  );
}

interface BindProps {
  readonly api: Api;
  readonly bound: boolean;
  readonly done: () => void;
  readonly frame: Frame;
}

export function Bind({ api, bound, done, frame }: BindProps) {
  const [binding, setBinding] = useState<Binding>();
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [flaw, setFlaw] = useState<string>();
  const touch = useTouch();
  const start = async (old?: string): Promise<void> => {
    const answer = await api.bind(old);
    if (answer.kind === "ok") setBinding(answer.value);
    setCode("");
    setFlaw(answer.kind === "ok" ? undefined : why(answer));
  };
  const confirm = async (): Promise<void> => {
    setBusy(true);
    const answer = await api.confirm(code);
    setBusy(false);
    if (answer.kind === "ok") done();
    else setFlaw(why(answer));
  };
  useEffect(() => {
    if (!bound) void start();
  }, [api]);
  if (bound && !binding)
    return frame({
      act: (
        <Big disabled={!isSix(code)} onClick={() => void start(code)}>
          下一步
        </Big>
      ),
      body: (
        <Six
          name="手机上现在的 6 位"
          value={code}
          flaw={flaw}
          change={(value) => {
            setFlaw(undefined);
            setCode(value);
          }}
          enter={() => void start(code)}
        />
      ),
    });
  if (!binding)
    return frame({ body: <p class={flaw === undefined ? "hint" : "problem"}>{flaw ?? "正在准备…"}</p> });
  return frame({
    act: (
      <Big disabled={busy || !isSix(code)} onClick={() => void confirm()}>
        绑定
      </Big>
    ),
    body: (
      <>
        {touch ? (
          <>
            <a class="small" href={binding.link}>
              加到这台手机上
            </a>
            <details>
              <summary>用另一台手机扫</summary>
              <Qr text={binding.link} label="用另一台手机扫的二维码" />
            </details>
          </>
        ) : (
          <Qr text={binding.link} label="用手机扫的二维码" />
        )}
        <details>
          <summary>{touch ? "点了没反应，手动填" : "扫不了，手动填"}</summary>
          <Copy label="密钥" text={binding.secret} />
        </details>
        <Six
          name="手机上显示的 6 位"
          eager={!touch}
          value={code}
          flaw={flaw}
          change={(value) => {
            setFlaw(undefined);
            setCode(value);
          }}
          enter={() => void confirm()}
        />
      </>
    ),
  });
}
