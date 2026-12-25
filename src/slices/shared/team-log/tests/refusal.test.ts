import { expect, test } from "vitest";
import { refusalWords } from "../ui/web/refusal";

test("every refusal has words of its own, and an unknown one still says that the letter did not go", () => {
  const codes = ["noSubscription", "noAccess", "paused", "unavailable", "already_attached", "quota_exceeded", "media_too_large"];
  const words = [...codes, "busy"].map((code) => refusalWords(code, "ru"));
  expect(new Set(words).size).toBe(words.length);
  expect(refusalWords(undefined, "ru")).toBe(refusalWords("busy", "ru"));
});
