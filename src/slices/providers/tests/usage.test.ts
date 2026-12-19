import type { Directory } from "@contract";
import { expect, test } from "vitest";
import { formatLeft, readMeters, withNoTelemetry } from "../ui/web/usage";

test("time left is two parts at most, under a minute is one minute, in three languages", () => {
  expect(formatLeft(3 * 86400 + 5 * 3600 + 120, "en")).toBe("3 days 5 hours");
  expect(formatLeft(3 * 86400 + 5 * 3600, "ru")).toBe("3 дня 5 часов");
  expect(formatLeft(5 * 3600 + 120, "pt-BR")).toBe("5 horas 2 minutos");
  expect(formatLeft(10, "en")).toBe("1 minute");
});

test("meters keep valid percentages only and an unknown reading is not zero", () => {
  const now = 1_000;
  expect(readMeters(undefined, now)).toEqual({});
  const read = readMeters([{ window: 300, usedPercent: 40, resetsAt: now + 100 }], now);
  expect(JSON.stringify(read)).not.toContain("NaN");
});

test("withNoTelemetry removes the usage limits of every subscription and nothing else", () => {
  const team: Directory = {
    members: [],
    machines: [],
    subscriptions: [{ id: "s", name: "S", ownerId: "o", provider: "Claude", enabled: true, limits: { window: 10 } }],
  };
  const clean = withNoTelemetry(team);
  expect(clean.subscriptions[0]).toEqual({ id: "s", name: "S", ownerId: "o", provider: "Claude", enabled: true });
  expect(team.subscriptions[0]?.limits).toEqual({ window: 10 });
});
