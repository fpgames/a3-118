import type { ComponentChildren } from "preact";
import { useLayoutEffect, useRef } from "preact/hooks";
import { Big } from "./button.tsx";

interface DialogProps {
  readonly title: string;
  readonly size?: "narrow" | "wide" | undefined;
  readonly danger?: boolean;
  readonly no?: string;
  readonly back?: () => void;
  readonly busy?: boolean | undefined;
  readonly act?: ComponentChildren;
  readonly aside?: ComponentChildren;
  readonly onClose: () => void;
  readonly children?: ComponentChildren;
}

export function Dialog(props: DialogProps) {
  const {
    title,
    size = "",
    danger = false,
    no = "算了",
    busy = false,
    act,
    aside,
    onClose,
    children,
  } = props;
  const { back = onClose } = props;
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current;
    dialog?.showModal();
    return () => {
      dialog?.close();
    };
  }, []);
  return (
    <dialog
      ref={ref}
      class={`${danger ? "danger" : ""} ${size}`}
      aria-label={title}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
    >
      <h2>{title}</h2>
      <div class="dialog-body">{children}</div>
      <footer>
        {aside}
        <Big tone="secondary" disabled={busy} onClick={back}>
          {no}
        </Big>
        {act}
      </footer>
    </dialog>
  );
}
