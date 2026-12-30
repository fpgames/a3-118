import type { ComponentChildren } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";

const MOVES: Readonly<Record<string, (at: number, last: number) => number>> = {
  ArrowDown: (at, last) => Math.min(at + 1, last),
  ArrowUp: (at) => Math.max(at - 1, 0),
  Home: () => 0,
  End: (_, last) => last,
};

export interface Option {
  readonly id: string;
  readonly view: ComponentChildren;
}

interface MenuProps {
  readonly label: string;
  readonly spoken: string;
  readonly options: readonly Option[];
  readonly chosen: string;
  readonly disabled?: boolean;
  readonly choose: (id: string) => void;
  readonly children: ComponentChildren;
}

export function Menu({ label, spoken, options, chosen, disabled = false, choose, children }: MenuProps) {
  const [open, setOpen] = useState(false);
  const [box, trigger, list] = [
    useRef<HTMLDivElement>(null),
    useRef<HTMLButtonElement>(null),
    useRef<HTMLDivElement>(null),
  ];
  const all = (): readonly HTMLElement[] => [
    ...(list.current?.querySelectorAll<HTMLElement>("[role=option]") ?? []),
  ];
  const close = (): void => {
    setOpen(false);
    trigger.current?.focus();
  };
  useEffect(() => {
    if (!open) return undefined;
    all()
      .find((option) => option.ariaSelected === "true")
      ?.focus();
    const leave = ({ target }: Event): void => {
      if (target instanceof Node && box.current?.contains(target) !== true) setOpen(false);
    };
    document.addEventListener("pointerdown", leave);
    document.addEventListener("focusin", leave);
    return () => {
      document.removeEventListener("pointerdown", leave);
      document.removeEventListener("focusin", leave);
    };
  }, [open]);
  return (
    <div
      class="picker"
      ref={box}
      onKeyDown={(event) => {
        if (!open) return;
        const items = all();
        const next = MOVES[event.key]?.(
          items.findIndex((option) => option === document.activeElement),
          items.length - 1,
        );
        if (event.key !== "Escape" && next === undefined) return;
        event.preventDefault();
        event.stopPropagation();
        if (next === undefined) close();
        else items[next]?.focus();
      }}
    >
      <button
        ref={trigger}
        type="button"
        class="picked"
        disabled={disabled}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={spoken}
        onClick={() => {
          setOpen(!open);
        }}
      >
        {children}
        <svg class="down" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M3 5.5l5 5 5-5" />
        </svg>
      </button>
      {open && (
        <div class="options" role="listbox" aria-label={label} ref={list}>
          {options.map(({ id, view }) => (
            <button
              key={id}
              type="button"
              role="option"
              aria-selected={id === chosen}
              onClick={() => {
                close();
                choose(id);
              }}
            >
              {view}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

interface SelectProps {
  readonly label: string;
  readonly options: readonly { readonly id: string; readonly name: string; readonly about?: string }[];
  readonly chosen: string;
  readonly disabled?: boolean;
  readonly choose: (id: string) => void;
}

export function Select({ label, options, chosen, disabled = false, choose }: SelectProps) {
  const name = options.find((one) => one.id === chosen)?.name ?? "选一个";
  const shown = options.map(({ id, name: title, about = "" }) => ({
    id,
    view: (
      <span>
        <b>{title}</b>
        {about !== "" && <small>{about}</small>}
      </span>
    ),
  }));
  return (
    <Menu
      label={label}
      spoken={`${label}：${name}`}
      options={shown}
      chosen={chosen}
      disabled={disabled}
      choose={choose}
    >
      <b>{name}</b>
    </Menu>
  );
}
