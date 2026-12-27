import { expect, it } from "vitest";
import { balancedObjects } from "./api";

const texts = (text: string) => [...balancedObjects(text)].map((o) => o.text);

it("finds the top-level objects in order, with where each one stands", () => {
  const text = 'Sure: {"a":{"b":1}} and then {"c":2}.';
  const found = [...balancedObjects(text)];
  expect(found.map((o) => o.text)).toEqual(['{"a":{"b":1}}', '{"c":2}']);
  for (const o of found) expect(text.slice(o.start, o.end)).toBe(o.text);
  expect(text.slice(0, found[0]?.start)).toBe("Sure: ");
  expect(text.slice(found[1]?.end ?? 0)).toBe(".");
});

it("braces and quotes inside strings, escaped or not, do not count", () => {
  expect(texts('{"x":"}{","y":"a \\" } b","z":"\\\\"} {"n":1}')).toEqual([
    '{"x":"}{","y":"a \\" } b","z":"\\\\"}',
    '{"n":1}',
  ]);
});

it("stops at an object that never closes, and finds nothing without a brace", () => {
  expect(texts('{"a":1} {"b":{"c":2}')).toEqual(['{"a":1}']);
  expect(texts('{"a":"}')).toEqual([]);
  expect(texts("no objects here")).toEqual([]);
  expect(texts("")).toEqual([]);
});
