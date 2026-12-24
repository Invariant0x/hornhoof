import type { Directory } from "@contract";
import { expect, test } from "vitest";
import { formatLeft, period, periodLabel, readMeters, withNoTelemetry } from "../ui/web/usage";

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

test("F45: the daily and the monthly windows of Antigravity are read and the length is kept", () => {
  const now = 1_000_000;
  const win = (minutes: number, used = 40, ahead = 600) => ({ minutes, percent: used, reset: now + ahead });
  // Only a daily window: it takes the short slot.
  expect(readMeters([win(1440)], now).window).toMatchObject({ percent: 40, minutes: 1440 });
  // Only a monthly window: it takes the long slot.
  expect(readMeters([win(43200, 7, 20 * 86400)], now).week).toMatchObject({ percent: 7, minutes: 43200 });
  // Two windows in a slot: the more exhausted one (here 5 h at 20 % over 24 h at 10 %, 7 days at 40 % over a month at 30 %).
  const all = readMeters([win(1440, 10), win(300, 20), win(43200, 30, 20 * 86400), win(10080, 40, 6 * 86400)], now);
  expect([all.window?.minutes, all.week?.minutes]).toEqual([300, 10080]);
  // A reset beyond its own window is not believed.
  expect(readMeters([win(1440, 40, 3 * 86400)], now)).toEqual({});
  // The windows go to the roster with their real length.
  const shown = period(readMeters([win(1440, 10), win(43200, 30, 20 * 86400)], now), now, "en");
  expect(shown).toMatchObject({ window: 10, windowMinutes: 1440, week: 30, weekMinutes: 43200 });
  expect(period(readMeters([win(300), win(10080, 5, 86400)], now), now, "en")).toMatchObject({
    windowMinutes: 300,
    weekMinutes: 10080,
  });
});

test("F45: the name of a window follows the interface language", () => {
  expect([300, 1440, 10080, 43200].map((m) => periodLabel(m, "en"))).toEqual(["5 hr", "24 hr", "7 days", "30 days"]);
  expect([300, 1440, 10080, 43200].map((m) => periodLabel(m, "ru"))).toEqual(["5 ч", "24 ч", "7 дней", "30 дней"]);
  expect([300, 1440, 10080, 43200].map((m) => periodLabel(m, "pt-BR"))).toEqual(["5 h", "24 h", "7 dias", "30 dias"]);
  // The days follow the plural forms of the language, not one fixed word.
  expect([2880, 4320, 7200, 10080, 43200].map((m) => periodLabel(m, "ru"))).toEqual(["2 дня", "3 дня", "5 дней", "7 дней", "30 дней"]);
  expect(periodLabel(2880, "en")).toBe("2 days");
});

test("F45 N1: a monthly window of 28–31 days is read, and a reset up to 31 days ahead is believed", () => {
  const now = 1_000_000;
  const win = (minutes: number, used: number, ahead: number) => ({ minutes, percent: used, reset: now + ahead });
  // The 1st of a 31-day month: the next reset is 30.9 days away, beyond a fixed 30 days.
  expect(readMeters([win(43200, 7, Math.round(30.9 * 86400))], now).week).toMatchObject({ percent: 7, minutes: 43200 });
  // A provider that reports the real length of the month: 28 and 31 days.
  expect(readMeters([win(40320, 9, 27 * 86400)], now).week).toMatchObject({ minutes: 40320 });
  expect(readMeters([win(44640, 9, 31 * 86400)], now).week).toMatchObject({ minutes: 44640 });
  // The label follows the real length.
  expect([40320, 43200, 44640].map((m) => periodLabel(m, "ru"))).toEqual(["28 дней", "30 дней", "31 день"]);
  // Not a month and not believable: refused.
  expect(readMeters([win(50000, 9, 20 * 86400)], now)).toEqual({});
  expect(readMeters([win(43200, 9, 32 * 86400)], now)).toEqual({});
});

test("F45 N2: when a slot has two windows, the more exhausted one is shown; on a tie the shorter one", () => {
  const now = 1_000_000;
  const win = (minutes: number, used: number, ahead: number) => ({ minutes, percent: used, reset: now + ahead });
  // The daily limit is nearly used up while the 5-hour one is not: the daily one is shown.
  expect(readMeters([win(300, 20, 3600), win(1440, 80, 20 * 3600)], now).window).toMatchObject({ percent: 80, minutes: 1440 });
  // A tie: the shorter window.
  expect(readMeters([win(1440, 50, 20 * 3600), win(300, 50, 3600)], now).window).toMatchObject({ minutes: 300 });
  // The long slot: the month at 60 % over the week at 10 %.
  expect(readMeters([win(10080, 10, 86400), win(43200, 60, 20 * 86400)], now).week).toMatchObject({ percent: 60, minutes: 43200 });
  // An unbelievable window does not take part.
  expect(readMeters([win(300, 10, 3600), win(1440, 90, 3 * 86400)], now).window).toMatchObject({ percent: 10, minutes: 300 });
});

test("F45: a window without a reset time is shown without time left, a past reset is not shown", () => {
  const now = 1_000_000;
  for (const reset of [undefined, null]) {
    const read = readMeters([{ minutes: 300, percent: 60, reset }, { minutes: 10080, percent: 0, reset }], now);
    expect(period(read, now, "ru")).toStrictEqual({ window: 60, windowMinutes: 300, week: 0, weekMinutes: 10080 });
  }
  expect(readMeters([{ minutes: 300, percent: 60, reset: now }], now)).toEqual({});
  expect(readMeters([{ minutes: 300, percent: 60, reset: "soon" }], now)).toEqual({});
});
