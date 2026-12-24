import rules from "../../contract/rules.json";
import { cost, milestones, valid } from "./catalog";

export type Joint = Readonly<{
  id: number;
  parent: string;
  entry: string;
  gap: number;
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
  job?: Order;
}>;
export const buildTime = rules.duration;

// Earlier saves used a fixed twenty-second animation and had no duration.
export function restoredElapsed(job: Order) {
  const duration = job.duration ?? 20_000;
  if (!Number.isFinite(duration) || duration <= 0 || !Number.isFinite(job.elapsed)) return 0;
  return buildTime * Math.min(1, Math.max(0, job.elapsed / duration));
}

// The bridge provides the list of compatible sockets. No knowledge of an
// exchange, subscriptions or fiat currencies is needed for a shipyard.
export function reserve(
  ship: Ship,
  id: number,
  ports: readonly number[],
  joint?: Joint,
  completedMilestones = 0,
): Ship {
  if (
    ship.job ||
    !valid(id) ||
    id === 1 ||
    ship.ids.includes(id) ||
    !ports.includes(id) ||
    !Number.isFinite(ship.credits) ||
    cost(id) > ship.credits ||
    !Number.isFinite(completedMilestones) ||
    milestones(id) > completedMilestones
  )
    return ship;
  return {
    ...ship,
    credits: ship.credits - cost(id),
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
    ...(ship.job.joint ? { joints: [...(ship.joints ?? []), ship.job.joint] } : {}),
  };
}
// Preview counts a pending job once. The project ledger owns the real balance.
export function spent(ship: Ship): number {
  const paid = new Set(ship.ids);
  if (ship.job) paid.add(ship.job.id);
  paid.delete(1);
  return [...paid].reduce((sum, id) => sum + cost(id), 0);
}
const previewBudget = rules.prices.reduce((sum, price, index) => sum + (index === 0 ? 0 : price), 0);
export const maxMilestones = Math.max(0, ...rules.milestones);
export function preview(ids: readonly number[]): Ship {
  return { ids, credits: Math.max(0, previewBudget - spent({ ids, credits: 0 })) };
}
