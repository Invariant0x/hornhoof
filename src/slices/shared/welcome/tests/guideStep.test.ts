import { expect, test } from "vitest";
import { guideStep } from "../ui/web/onboarding";

test("the guide opens on connecting for a known captain or unfinished onboarding, never on the welcome hash", () => {
  expect(guideStep(false, undefined, "")).toBe(3);
  expect(guideStep(undefined, { name: "A", email: "a@x.io" }, "")).toBe(3);
  expect(guideStep(undefined, { name: "A" }, "")).toBe(1);
  expect(guideStep(true, null, "")).toBe(1);
  expect(guideStep(false, { name: "A", email: "a@x.io" }, "#welcome")).toBe(1);
});

test("the pinned ship name is the trimmed typed one, else the current", async () => {
  const { shipNameOf } = await import("../ui/web/onboarding");
  expect(shipNameOf("  Keel ", "Old")).toBe("Keel");
  expect(shipNameOf("   ", "Old")).toBe("Old");
  expect(shipNameOf(undefined, "Old")).toBe("Old");
});

test("the guide opens by itself for an owner who has not started, or on #welcome", async () => {
  const { opensGuide } = await import("../ui/web/onboarding");
  expect(opensGuide(true, false, "")).toBe(true);
  expect(opensGuide(true, true, "#welcome")).toBe(true);
  expect(opensGuide(true, true, "")).toBe(false);
  expect(opensGuide(false, false, "#welcome")).toBe(false);
});
