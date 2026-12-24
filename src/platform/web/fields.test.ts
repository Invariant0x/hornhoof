import { expect, it } from "vitest";
import { fields, isRecord } from "./api";

it("a record is a JSON object, not null and not an array", () => {
  expect([{}, { a: 1 }].map(isRecord)).toEqual([true, true]);
  expect([null, [], "x", 1, undefined].map(isRecord)).toEqual([false, false, false, false, false]);
});

it("a text field is a string, empty only when the rule allows it", () => {
  expect(fields.text("a", "id")).toBe("a");
  expect(() => fields.text("", "id")).toThrow("Invalid field: id");
  expect(() => fields.text(1, "id")).toThrow("Invalid field: id");
  expect(fields.text("", "order", { empty: true })).toBe("");
  expect(() => fields.text(null, "order", { empty: true })).toThrow("Invalid field: order");
  expect(fields.optionalText(undefined, "at")).toBeUndefined();
  expect(fields.optionalText(null, "at")).toBeUndefined();
  expect(fields.optionalText("", "at", { empty: true })).toBe("");
  expect(() => fields.optionalText(3, "at")).toThrow("Invalid field: at");
});

it("a number field is finite, and not below the rule's minimum when there is one", () => {
  expect(fields.number(-5, "since")).toBe(-5);
  expect(() => fields.number(-5, "since", { min: 0 })).toThrow("Invalid number: since");
  expect(fields.number(0, "since", { min: 0 })).toBe(0);
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, "1", null]) {
    expect(() => fields.number(bad, "n")).toThrow("Invalid number: n");
  }
  expect(fields.optionalNumber(null, "n", { min: 0 })).toBeUndefined();
  expect(() => fields.optionalNumber(-1, "n", { min: 0 })).toThrow("Invalid number: n");
});

it("an enum field is one of the allowed values, with its type", () => {
  const kinds = new Set<"task" | "ops_watch">(["task", "ops_watch"]);
  const kind: "task" | "ops_watch" = fields.oneOf("task", kinds, "kind");
  expect(kind).toBe("task");
  expect(() => fields.oneOf("other", kinds, "kind")).toThrow("Invalid enum: kind");
  expect(() => fields.oneOf(1, kinds, "kind")).toThrow("Invalid enum: kind");
  expect(fields.optionalOneOf(undefined, kinds, "kind")).toBeUndefined();
  expect(fields.optionalOneOf(null, kinds, "kind")).toBeUndefined();
  expect(() => fields.optionalOneOf("x", kinds, "kind")).toThrow("Invalid enum: kind");
});
