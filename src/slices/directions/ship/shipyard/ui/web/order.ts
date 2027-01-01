import rules from "../../contract/rules.json";
import keel from "../../contract/keel.json";
import { cost, valid } from "./catalog";
import { itemCatalog, type Item } from "./items";

export type Joint = Readonly<{
  id: number;
  parent: string;
  entry: string;
  gap: number;
  /** Local dimensions before turning. Station is only for an opening on a longitudinal passage. */
  w?: number;
  d?: number;
  station?: number;
  /** Suppressed side hatches, indexed before the room turns. */
  closed?: readonly number[];
  connections?: readonly { parent: string; entry: string }[];
}>;
export type Order = Readonly<{
  id: number;
  elapsed: number;
  duration?: number;
  startedAt?: number;
  joint?: Joint;
}>;
export type Ship = Readonly<{
  ids: readonly number[];
  credits: number;
  joints?: readonly Joint[];
  items?: readonly Item[];
  job?: Order;
}>;
export const buildTime = rules.duration;

/** Completed joints and an order in progress retain their original layout. */
export function hasSpine(ship: Ship, mounted: boolean) {
  const first = ship.joints?.[0] ?? ship.job?.joint;
  return first ? first.w !== undefined : mounted;
}

// Earlier saves used a fixed twenty-second animation and had no duration.
export function restoredElapsed(job: Order) {
  const duration = job.duration ?? 20_000;
  if (!Number.isFinite(duration) || duration <= 0 || !Number.isFinite(job.elapsed)) return 0;
  return buildTime * Math.min(1, Math.max(0, job.elapsed / duration));
}

const runWalls = new Set(keel.passages.flatMap(({ id }) => [id + ".p", id + ".s"]));

function pricedJoint(joint: Joint, id: number) {
  if (joint.id !== id) return false;
  const { station } = joint;
  if (runWalls.has(joint.parent)) {
    if (typeof station !== "number" || !(station >= keel.start + keel.crossing && station <= keel.stern - keel.crossing))
      return false;
  } else if (station !== undefined) return false;
  else if (joint.w === undefined && joint.d === undefined) return true;
  return [joint.w, joint.d].every((n) => typeof n === "number" && n >= keel.minSide && n <= keel.maxSide);
}

// The bridge provides the list of compatible sockets.
export function reserve(
  ship: Ship,
  id: number,
  ports: readonly number[],
  joint?: Joint,
): Ship {
  if (joint && !pricedJoint(joint, id)) return ship;
  if (
    ship.job ||
    !valid(id) ||
    id === 1 ||
    ship.ids.includes(id) ||
    !ports.includes(id) ||
    !Number.isFinite(ship.credits) ||
    cost(id, joint) > ship.credits
  )
    return ship;
  return {
    ...ship,
    credits: ship.credits - cost(id, joint),
    job: { id, elapsed: 0, duration: buildTime, joint },
  };
}
export function advance(ship: Ship, milliseconds: number): Ship {
  if (!ship.job || !Number.isFinite(milliseconds) || milliseconds <= 0) return ship;
  const elapsed = ship.job.elapsed + milliseconds;
  if (elapsed < buildTime) return { ...ship, job: { ...ship.job, elapsed } };
  return {
    ids: [...ship.ids, ship.job.id],
    credits: ship.credits,
    ...(ship.items?.length ? { items: ship.items } : {}),
    ...(ship.job.joint ? { joints: [...(ship.joints ?? []), ship.job.joint] } : {}),
  };
}
// Preview counts a pending job once. The project ledger owns the real balance.
export function spent(ship: Ship): number {
  const paid = new Set(ship.ids);
  if (ship.job) paid.add(ship.job.id);
  paid.delete(1);
  const equipment = ship.items?.reduce((sum, item) => sum + itemCatalog[item.kind].price, 0) ?? 0;
  return [...paid].reduce((sum, id) => {
    const joint = ship.job?.id === id ? ship.job.joint : ship.joints?.find((j) => j.id === id);
    return sum + cost(id, joint);
  }, equipment);
}
const previewBudget = rules.prices.reduce((sum, price, index) => sum + (index === 0 ? 0 : price), 0);
export function preview(ids: readonly number[], cargo?: Pick<Ship, "items" | "joints">): Ship {
  return { ids, ...cargo, credits: Math.max(0, previewBudget - spent({ ids, credits: 0, ...cargo })) };
}
