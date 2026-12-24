import type { Connection, Directory, UsageLimits } from "@contract";
import { machinesFor } from "./directory";

// F100: one subscription of a person on several computers: a record per sign-in, one row per `group`.

export type Entry = { id: string; records: [Connection, ...Connection[]] };

export const sameSubscription = (a: Connection, b: Connection) =>
  a.id === b.id || (!!a.group && a.group === b.group && a.ownerId === b.ownerId && a.provider === b.provider);

/** Every record of the subscription `item` is of, itself last: while the others are taken off, its card stays open and
 * a refusal is read on it. */
export const withItsOthers = (list: Connection[], item: Connection) => [
  ...list.filter((s) => s.id !== item.id && sameSubscription(s, item)),
  item,
];

/** The rows of `list`, in the order their first records stand, each with its records by computer. */
export function entries(data: Directory, list: Connection[]): Entry[] {
  const rows: Entry[] = [];
  const computer = (s: Connection) => machinesFor(data, s)[0]?.name ?? "";
  for (const record of list) {
    const row = rows.find(({ records }) => sameSubscription(records[0], record));
    if (row) row.records.push(record);
    else rows.push({ id: record.group ? `${record.ownerId}/${record.provider}/${record.group}` : record.id, records: [record] });
  }
  for (const row of rows) row.records.sort((a, b) => computer(a).localeCompare(computer(b)));
  return rows;
}

/** The rows of the subscriptions of which some record was found: one found shows the whole. */
export const shownRows = (data: Directory, found: readonly unknown[]) =>
  entries(data, data.subscriptions).filter(({ records }) => records.some((s) => found.includes(s)));

/** The record a row speaks for and opens: the one that needs its owner, else the one with the freshest figures. */
export const standsFor = (entry: Entry) => entry.records.find((s) => s.limitsState === "signed-out") ?? freshest(entry);

// A window whose reset has passed is not given at all, and usage only grows within one, so the larger percent is
// the later reading.
const used = (l: UsageLimits) => l.used ?? Math.max(l.window ?? 0, l.week ?? 0);

/** The record whose figures stand for the subscription: the freshest reading, else the first record. */
export function freshest({ records }: Entry) {
  const known = records.filter(({ limits, limitsState }) => limits && !limitsState);
  return known.reduce((best, s) => (used(s.limits!) > used(best.limits!) ? s : best), known[0] ?? records[0]) as Connection;
}

const WEEK = 7 * 24 * 60;
/** Whether the only window the subscription's row draws is the seven days, which the column's title then names. */
export function weekOnly({ window, week, weekMinutes }: UsageLimits) {
  return window === undefined && week !== undefined && (weekMinutes ?? WEEK) === WEEK;
}
