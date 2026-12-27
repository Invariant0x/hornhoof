import { chooseConnections, fits, freePorts, portsById, previewDock, type Placement } from "./docking";
import { order, rooms, type Plan } from "./plan";

/** All rooms of the catalogue, in build order. */
export const catalogue = order.map((id) => rooms.find((r) => r.id === id)!);

/** The rooms of the catalogue the plan already has. */
export const builtRooms = (plan: Plan) => catalogue.filter((r) => plan.ids.includes(r.id));

/** Where each room not yet built could dock, and which of them can be built at all. */
export function buildOptions(plan: Plan, ports = freePorts(plan)) {
  const options = new Map(order.filter((id) => !plan.ids.includes(id)).map((id) => [id, fits(plan, id, ports)]));
  const compatible = Array.from(options)
    .filter(([, v]) => v.length)
    .map(([id]) => id);
  return { options, compatible };
}

/** Docks the room at the chosen outlet of its choices, clearing the skipped passages; undefined (nothing cleared) when there is no such outlet. */
export function latchAt(
  choices: readonly Placement[] | undefined,
  key: string,
  plan: Plan,
  ports: ReturnType<typeof freePorts>,
  skipped: Set<string>,
): Placement | undefined {
  const p = choices?.find((candidate) => candidate.out.key === key);
  if (!p) return undefined;
  skipped.clear();
  return previewDock(plan, p.out, p.entry, p.joint.gap, skipped, ports);
}

/** The passage set with this outlet skipped or restored, and the draft connected accordingly; undefined if not offered. */
export function togglePassage(draft: Placement, skipped: ReadonlySet<string>, key: string) {
  if (!draft.offers.some((o) => o.outlet === key)) return undefined;
  const next = new Set(skipped);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  return { skipped: next, draft: chooseConnections(draft, next) };
}

/** The draft moved along the dock to this offset; the same draft when the gap does not change. */
export function slideDock(
  plan: Plan,
  p: Placement,
  gap: number,
  skipped: ReadonlySet<string>,
  ports: ReturnType<typeof freePorts>,
): Placement {
  const next = previewDock(plan, p.out, p.entry, gap, skipped, ports);
  return p.joint.gap === next.joint.gap ? p : next;
}

/** The draft turned to the room's next entry port. */
export function turnDock(
  plan: Plan,
  p: Placement,
  skipped: ReadonlySet<string>,
  ports: ReturnType<typeof freePorts>,
): Placement {
  const all = portsById.get(p.room.id)!;
  const next = all[(all.indexOf(p.entry) + 1) % all.length]!;
  return previewDock(plan, p.out, next, p.joint.gap, skipped, ports);
}

/** Whether the address asks for a sample ship only (`#cabin` or `#<number of rooms>`), as the art pages do. */
export const sampleHash = (hash: string) => /^#(cabin|[0-9]+)$/.test(hash);

/** How many rooms the sample ship of this address has: one for `#cabin`, the linked count for `#<number>`; else none. */
export function sampleRooms(hash: string, linked: () => number): number | undefined {
  if (hash === "#cabin") return 1;
  return /^#\d+$/.test(hash) ? linked() : undefined;
}
