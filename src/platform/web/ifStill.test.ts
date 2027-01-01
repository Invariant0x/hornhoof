import { expect, it } from "vitest";
import { ifStill } from "./api";

it("a late answer replaces what asked for it, only while it is untouched", () => {
  const asked = { url: "sent" };
  const next = { url: "saved" };
  expect(ifStill(asked, next)(asked)).toBe(next);
  const changed = { url: "sent" };
  expect(ifStill(asked, next)(changed)).toBe(changed);
});
