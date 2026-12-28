import { expect, it } from "vitest";
import { createTurnKeyGenerator, stableRequestId } from "../ui/web/requestId";

it("assigns distinct per-submission keys across identical phrases, 12+ turns, and reloads while deduping one retry", () => {
  const firstMount = createTurnKeyGenerator();
  const seen = new Set<string>();
  for (let i = 0; i < 16; i += 1) {
    const turnKey = firstMount();
    const missionId = stableRequestId("mission", "mira", turnKey, "да");
    const retryId = stableRequestId("mission", "mira", turnKey, "да");
    expect(retryId).toBe(missionId);
    expect(missionId).toMatch(/^[a-zA-Z0-9_-]{1,64}$/);
    expect(seen.has(missionId)).toBe(false);
    seen.add(missionId);
  }

  const reloadedMount = createTurnKeyGenerator();
  const reloadId = stableRequestId("mission", "mira", reloadedMount(), "да");
  expect(seen.has(reloadId)).toBe(false);

  const prepareA = stableRequestId("prepare", "mira", firstMount(), "Подготовить план");
  const prepareB = stableRequestId("prepare", "mira", firstMount(), "Подготовить план");
  expect(prepareA).not.toBe(prepareB);
  expect(prepareA).toMatch(/^[a-zA-Z0-9_-]{1,64}$/);

  const chatId = stableRequestId("chat", "mira", firstMount(), "да");
  expect(`direct_${chatId}`).toMatch(/^[a-zA-Z0-9_-]{1,64}$/);
});
