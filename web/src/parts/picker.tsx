import type { Choice } from "../model/order.ts";
import { Menu } from "./menu.tsx";

interface PickerProps {
  readonly choices: readonly Choice[];
  readonly chosen: string;
  readonly choose: (id: string) => void;
}

export function Picker({ choices, chosen, choose }: PickerProps) {
  const name = choices.find((one) => one.id === chosen)?.name ?? "选一条流水线";
  const waiting = choices.reduce((sum, one) => sum + one.waiting, 0);
  const options = choices.map((one) => ({
    id: one.id,
    view: (
      <>
        <span>
          <b>{one.name}</b>
          {one.when !== "" && <small>{one.when}</small>}
          <small class="route">{one.route}</small>
        </span>
        {one.waiting > 0 && <em>{one.waiting}</em>}
        {one.busy > 0 && <i>{one.busy} 张在做</i>}
      </>
    ),
  }));
  return (
    <Menu
      label="流水线"
      spoken={`流水线：${name}${waiting > 0 ? `，有 ${waiting} 张等你处理` : ""}`}
      options={options}
      chosen={chosen}
      choose={choose}
    >
      <small>流水线</small>
      <b>{name}</b>
      {waiting > 0 && <em>{waiting}</em>}
    </Menu>
  );
}
