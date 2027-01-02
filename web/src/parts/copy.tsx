import { useState } from "preact/hooks";
import { Small } from "./button.tsx";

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
