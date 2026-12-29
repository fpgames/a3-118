import { expect, test } from "vitest";
import { generate } from "./generate.ts";

const wrap = (definitions: Record<string, unknown>) => ({ "x-protocol": 1, $defs: definitions });

test("先写被用到的类型，可以不填的字段标出来", () => {
  const code = generate(
    wrap({
      Outer: { type: "object", properties: { inner: { $ref: "#/$defs/Inner" } }, required: ["inner"] },
      Inner: { type: "object", properties: { note: { type: ["string", "null"] } } },
    }),
  );
  expect(code.indexOf("export const Inner")).toBeLessThan(code.indexOf("export const Outer"));
  expect(code).toContain('"note": z.string().nullable().optional()');
  expect(code).toContain('"inner": Inner }');
});

test("数组和可以为空的对象都写得出来", () => {
  const code = generate(
    wrap({
      Inner: { type: "object", properties: {} },
      Outer: {
        type: "object",
        properties: {
          all: { type: "array", items: { $ref: "#/$defs/Inner" } },
          one: { anyOf: [{ $ref: "#/$defs/Inner" }, { type: "null" }] },
        },
        required: ["all"],
      },
    }),
  );
  expect(code).toContain('"all": z.array(Inner), "one": Inner.nullable().optional()');
});

test("遇到不认识的写法就停下，不猜", () => {
  expect(() => generate(wrap({ Odd: { type: "object", patternProperties: {} } }))).toThrow(
    "patternProperties",
  );
  expect(() => generate(wrap({ Odd: { type: "array" } }))).toThrow("每一项");
  expect(() => generate(wrap({ A: { $ref: "#/$defs/B" }, B: { $ref: "#/$defs/A" } }))).toThrow("绕成了圈");
});
