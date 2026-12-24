import { expect, test } from "vitest";
import { describe } from "../ui/web/view";

test("checks the API response before showing success", () => {
  expect(describe({ ready: true })).toBe("API подключён");
  expect(() => describe({ ready: "true" })).toThrow();
});
