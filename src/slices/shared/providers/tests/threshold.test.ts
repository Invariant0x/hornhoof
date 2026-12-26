import { expect, test } from "vitest";
import { countedPercent } from "../ui/web/usage";
import shared from "./threshold_cases.json?raw";

// The same cases are read by the server's test of `threshold.rs`: both must count the same window.
type Case = { name: string; antigravity: boolean; figures: object; used: number | null };
const { now, cases } = JSON.parse(shared) as { now: number; cases: Case[] };

test.each(cases)("F45 threshold: $name", ({ figures, antigravity, used }) => {
  expect(countedPercent(figures, antigravity, now)).toBe(used ?? undefined);
});
