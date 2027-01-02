import { useState } from "preact/hooks";
import { Small } from "./button.tsx";
import { Icon } from "./icon.tsx";

interface CopyProps {
  readonly label: string;
  readonly text: string;
}

export function CopyButton({ text }: { readonly text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <Small
      onClick={() =>
        void navigator.clipboard.writeText(text).then(() => {
          setCopied(true);
        })
      }
    >
      {copied ? "复制好了" : "复制"}
    </Small>
  );
}

export function Copy({ label, text }: CopyProps) {
  return (
    <div class="copy">
      <small>{label}</small>
      <code>{text}</code>
      <CopyButton text={text} />
    </div>
  );
}

export function CopyChip({ label, text, named = false }: CopyProps & { readonly named?: boolean }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      class={`chip ${copied ? "done" : ""}`}
      title={`复制${label}`}
      aria-label={`复制${label} ${text}`}
      onClick={() =>
        void navigator.clipboard.writeText(text).then(() => {
          setCopied(true);
        })
      }
    >
      {named && <small>{label}</small>}
      <code>{text.replace("https://", "")}</code>
      <Icon kind={copied ? "check" : "copy"} />
    </button>
  );
}
