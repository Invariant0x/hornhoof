import { expect, test } from "vitest";
import { phaseAt } from "../ui/web/scene";
test("the closed hull opens once and stays open", () => {
  expect([-0.1, 0, 0.9, 1.8, 8].map(phaseAt)).toEqual([0, 0, 0.5, 1, 1]);
});
