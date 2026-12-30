import { useEffect, useRef, useState } from "preact/hooks";
import type { Choice } from "../model/order.ts";
import { Plate, Slant } from "./plate.tsx";
import { tabPlate } from "./shape.ts";

const MOVES: Readonly<Record<string, (at: number, last: number) => number>> = {
  ArrowDown: (at, last) => Math.min(at + 1, last),
  ArrowUp: (at) => Math.max(at - 1, 0),
  Home: () => 0,
  End: (_, last) => last,
};

interface PickerProps {
  readonly choices: readonly Choice[];
  readonly chosen: string;
  readonly choose: (id: string) => void;
}

export function Picker({ choices, chosen, choose }: PickerProps) {
  const [open, setOpen] = useState(false);
  const [box, trigger, list] = [
    useRef<HTMLDivElement>(null),
    useRef<HTMLButtonElement>(null),
    useRef<HTMLDivElement>(null),
  ];
  const name = choices.find((one) => one.id === chosen)?.name ?? "选一条流水线";
  const waiting = choices.reduce((sum, one) => sum + one.waiting, 0);
  const options = (): readonly HTMLElement[] => [
    ...(list.current?.querySelectorAll<HTMLElement>("[role=option]") ?? []),
  ];
  const close = (): void => {
    setOpen(false);
    trigger.current?.focus();
  };
  useEffect(() => {
    if (!open) return undefined;
    options()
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
        const all = options();
        const next = MOVES[event.key]?.(
          all.findIndex((option) => option === document.activeElement),
          all.length - 1,
        );
        if (event.key !== "Escape" && next === undefined) return;
        event.preventDefault();
        event.stopPropagation();
        if (next === undefined) close();
        else all[next]?.focus();
      }}
    >
      <button
        ref={trigger}
        type="button"
        class="picked"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={`流水线：${name}${waiting > 0 ? `，有 ${waiting} 张等你处理` : ""}`}
        onClick={() => {
          setOpen(!open);
        }}
      >
        <Plate
          paints={[{ shape: tabPlate, fill: "var(--glass-panel)", line: "var(--picked-edge)", width: 1.6 }]}
        >
          <Slant>{name}</Slant>
          <svg class="down" viewBox="0 0 16 16" aria-hidden="true">
            <path d="M2 5l6 6 6-6" />
          </svg>
        </Plate>
        {waiting > 0 && <em>{waiting}</em>}
      </button>
      {open && (
        <div class="options" role="listbox" aria-label="流水线" ref={list}>
          {choices.map((one) => (
            <button
              key={one.id}
              type="button"
              role="option"
              aria-selected={one.id === chosen}
              onClick={() => {
                close();
                choose(one.id);
              }}
            >
              <span>
                <b>
                  <Slant>{one.name}</Slant>
                </b>
                {one.when !== "" && <small>{one.when}</small>}
                <small class="route">{one.route}</small>
              </span>
              {one.waiting > 0 && <em>{one.waiting}</em>}
              {one.busy > 0 && <i>{one.busy} 张在做</i>}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
