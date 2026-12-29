type Schema = Readonly<Record<string, unknown>>;

const KNOWN = new Set([
  "$ref",
  "type",
  "enum",
  "const",
  "properties",
  "required",
  "oneOf",
  "anyOf",
  "items",
  "format",
  "minimum",
  "description",
]);

export function generate(root: unknown): string {
  const schema = object(root, "最外层");
  const definitions = object(schema["$defs"], "$defs");
  const done = new Map<string, string>();
  for (const name of Object.keys(definitions)) define(name, definitions, done, []);
  return [
    'import { z } from "zod";',
    "",
    `export const PROTOCOL = ${number(schema["x-protocol"], "x-protocol")};`,
    ...[...done].map(
      ([name, code]) => `\nexport const ${name} = ${code};\nexport type ${name} = z.infer<typeof ${name}>;`,
    ),
    "",
  ].join("\n");
}

function define(name: string, all: Schema, done: Map<string, string>, path: readonly string[]): void {
  if (done.has(name)) return;
  if (path.includes(name)) throw new Error(`类型绕成了圈：${[...path, name].join(" → ")}`);
  const code = write(object(all[name], name), name, (used) => {
    define(used, all, done, [...path, name]);
  });
  done.set(name, code);
}

function write(schema: Schema, where: string, use: (name: string) => void): string {
  const strange = Object.keys(schema).filter((key) => !KNOWN.has(key));
  if (strange.length > 0) throw new Error(`${where} 里有还不认识的写法：${strange.join("、")}`);
  const reference = schema["$ref"];
  if (typeof reference === "string") {
    const name = reference.replace("#/$defs/", "");
    use(name);
    return name;
  }
  if (Array.isArray(schema["anyOf"])) {
    const choices = schema["anyOf"].map((choice) => object(choice, where));
    const [only, ...others] = choices.filter((choice) => choice["type"] !== "null");
    if (!only || others.length > 0) throw new Error(`${where} 的类型太复杂`);
    return `${write(only, where, use)}.nullable()`;
  }
  if (Array.isArray(schema["oneOf"])) {
    const options = schema["oneOf"].map((option, index) =>
      write(object(option, where), `${where} 第 ${index + 1} 种`, use),
    );
    return `z.discriminatedUnion("kind", [${options.join(", ")}])`;
  }
  if (typeof schema["const"] === "string") return `z.literal(${JSON.stringify(schema["const"])})`;
  if (Array.isArray(schema["enum"])) return `z.enum(${JSON.stringify(schema["enum"])})`;
  const type = schema["type"];
  if (Array.isArray(type)) {
    const types: readonly unknown[] = type;
    const [only, ...others] = types.filter((one) => one !== "null");
    if (typeof only !== "string" || others.length > 0) throw new Error(`${where} 的类型太复杂`);
    return `${write({ ...schema, type: only }, where, use)}.nullable()`;
  }
  switch (type) {
    case "string":
      return "z.string()";
    case "boolean":
      return "z.boolean()";
    case "integer":
      return "z.int().nonnegative()";
    case "array":
      return `z.array(${write(object(schema["items"], `${where} 的每一项`), `${where} 的每一项`, use)})`;
    case "object":
      return writeObject(schema, where, use);
    default:
      throw new Error(`${where} 里有还不认识的类型：${JSON.stringify(type)}`);
  }
}

function writeObject(schema: Schema, where: string, use: (name: string) => void): string {
  const required = new Set(Array.isArray(schema["required"]) ? schema["required"] : []);
  const fields = Object.entries(object(schema["properties"], where)).map(([name, value]) => {
    const code = write(object(value, `${where}.${name}`), `${where}.${name}`, use);
    return `${JSON.stringify(name)}: ${code}${required.has(name) ? "" : ".optional()"}`;
  });
  return `z.object({ ${fields.join(", ")} })`;
}

function object(value: unknown, where: string): Schema {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error(`${where} 应该是一个对象`);
  }
  return Object.fromEntries(Object.entries(value));
}

function number(value: unknown, where: string): number {
  if (typeof value !== "number") throw new Error(`${where} 应该是数字`);
  return value;
}
