import { advance, buildTime, preview, restoredElapsed, spent, type Joint, type Ship } from "./order";
import { itemIssue, type Item, type ItemRoom } from "./items";

type PlanFloor = { ids: readonly number[]; rooms?: readonly ItemRoom[] };

function fitsInventory(items: readonly Item[] = [], plan: PlanFloor) {
  return items.every((item, i) => item.id === i + 1 && plan.ids.includes(item.room) &&
    !itemIssue(items, item, plan.rooms ?? []));
}

/** What the shipyard asks of the hull plan to check a stored order; the host passes the flight slice's functions. */
export type HullPorts<Plan extends { ids: readonly number[] }> = {
  restorePlan(ids: readonly number[], joints: readonly Joint[]): Plan;
  resolveJoint(plan: Plan, joint: Joint): { issue?: unknown; joint: Joint; room: { id: number } };
  firstFit(plan: Plan, id: number): { issue?: unknown; joint: Joint; room: { id: number } } | undefined;
};

/** The ship from a stored record, or undefined when the record is not a ship; a stored order resumes where it was. */
export function restoreShip<Plan extends PlanFloor>(
  cached: Ship | null | undefined,
  hull: HullPorts<Plan>,
): Ship | undefined {
  if (!cached || !Array.isArray(cached.ids)) return undefined;
  try {
    const joints = cached.joints ?? [];
    const plan = hull.restorePlan(cached.ids, joints);
    if (!fitsInventory(cached.items, plan)) return undefined;
    const ship = preview(plan.ids, { joints, items: cached.items });
    const job = cached.job;
    if (!job) return ship;
    if (!Number.isFinite(job.elapsed) || job.elapsed < 0) return ship;
    const initial = job.joint ? hull.resolveJoint(plan, job.joint) : hull.firstFit(plan, job.id);
    if (!initial || initial.issue || initial.room.id !== job.id) return ship;
    // A stored order is already paid: never re-check prices or charge again.
    const paid = { ...ship, credits: Number.isFinite(cached.credits) ? cached.credits : ship.credits };
    return advance(
      { ...paid, job: { ...job, joint: initial.joint, elapsed: 0, duration: buildTime } },
      restoredElapsed(job),
    );
  } catch {
    /* Older samples were saved without individual module positions. */
    return undefined;
  }
}

/** Whether a ship change is kept in this browser: a ship being looked at as a sample is kept only while it builds. */
export function keptLocally(review: boolean, next: Ship): boolean {
  return !review || !!next.job || !!next.joints?.length;
}

/** Materials available to build with: the project's, a sample's, or what this browser has earned. */
export function budget(project: { credits: number } | undefined, review: boolean, ship: Ship, earned: number): number {
  if (project) return project.credits;
  return review ? ship.credits : Math.max(0, earned - spent(ship));
}

/** Whether a stored ship is a ready-made sample rather than one built here: more rooms than the joints that attach them. */
export const isSampleShip = (ship: Ship) => ship.ids.length > (ship.joints?.length ?? 0) + 1;
