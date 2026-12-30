import type { ComponentChildren } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { Slant } from "./plate.tsx";

interface DialogProps {
  readonly title: string;
  readonly danger?: boolean;
  readonly onClose: () => void;
  readonly children: ComponentChildren;
}

export function Dialog({ title, danger = false, onClose, children }: DialogProps) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    dialog?.showModal();
    return () => {
      dialog?.close();
    };
  }, []);
  return (
    <dialog
      ref={ref}
      class={danger ? "danger" : ""}
      aria-label={title}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
    >
      <h2>
        <Slant>{title}</Slant>
      </h2>
      {children}
    </dialog>
  );
}
