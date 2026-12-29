export interface ServerEvent {
  readonly event: string;
  readonly data: string;
}

export interface Parsed {
  readonly events: readonly ServerEvent[];
  readonly rest: string;
}

export function parseEvents(text: string): Parsed {
  const blocks = text.split("\n\n");
  const rest = blocks.pop() ?? "";
  const events = blocks.flatMap((block) => {
    const lines = block.split("\n");
    const field = (name: string) =>
      lines
        .filter((line) => line.startsWith(`${name}:`))
        .map((line) => line.slice(name.length + 1).trimStart());
    const data = field("data");
    return data.length === 0 ? [] : [{ event: field("event")[0] ?? "message", data: data.join("\n") }];
  });
  return { events, rest };
}
