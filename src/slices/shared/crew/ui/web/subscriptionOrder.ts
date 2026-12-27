import type { Connection, Directory } from "@contract";
import { displayName } from "./catalog";
import { measured, primaryGroup } from "./cap";
import { machinesFor, usedPercent } from "./directory";

export type Order = { key: "name" | "machine" | "limit"; down: boolean };

/** A press on a title: the same one turns the order round; the limit opens with the most used first. */
export const press = (order: Order | undefined, key: Order["key"]): Order =>
  ({ key, down: order?.key === key ? !order.down : key === "limit" });

/** The percent used of the tightest window the row draws; none where the row shows no figure. */
function used(subscription: Connection) {
  const limits = subscription.limits ?? {};
  const groups = (limits.groups ?? []).filter(measured);
  const shown = groups.length ? (primaryGroup(subscription, groups) ?? { used: limits.used }) : limits;
  const windows = [usedPercent("window" in shown ? shown.window : undefined), usedPercent("week" in shown ? shown.week : undefined)]
    .filter((percent) => percent !== undefined);
  return windows.length ? Math.max(...windows) : usedPercent(shown.used);
}

/** Unknown figures and subscriptions without a machine stand last either way; equal ones go by name. */
export function ordered(data: Directory, list: Connection[], { key, down }: Order, language: string) {
  const value = (s: Connection) =>
    key === "name" ? displayName(s) : key === "machine" ? machinesFor(data, s)[0]?.name : used(s);
  return [...list].sort((a, b) => {
    const x = value(a), y = value(b);
    const byName = displayName(a).localeCompare(displayName(b), language);
    if (x === undefined || y === undefined) return Number(x === undefined) - Number(y === undefined) || byName;
    const difference = typeof x === "number" ? x - Number(y) : x.localeCompare(String(y), language);
    return difference * (down ? -1 : 1) || byName;
  });
}
