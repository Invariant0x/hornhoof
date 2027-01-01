import { attach, place, spans, type Placement } from "./docking";
import { sameLayout } from "./furnishings";
import { clearsHull, layout, type Equipment } from "./hull/profile";
import type { Pilot } from "./orbit";
import { pilotFrame, usesPilot01 } from "./pilot/cabin";
import { resolvePlan, type Plan } from "./plan";

type View = Pick<Pilot, "yard" | "count">;
type Phase = "choice" | "anchor" | "build" | "handoff";

export type AssemblyPlan = {
  plan: Plan;
  starter: boolean;
  placement?: Placement;
  phase: Phase;
  hasExtra: boolean;
  needExtra: boolean;
  building: boolean;
  sample: boolean;
};

function sameHull(a: Plan, b: Plan) {
  if (a.ids.length !== b.ids.length || a.links.length !== b.links.length) return false;
  for (let i = 0; i < a.ids.length; i++) if (a.ids[i] !== b.ids[i]) return false;
  for (let i = 0; i < a.links.length; i++) {
    const x = a.links[i]!, y = b.links[i]!;
    if (x.custom !== y.custom || x.outlet !== y.outlet || x.inlet !== y.inlet) return false;
    if (x.custom && (x.end[0] !== y.end[0] || x.end[1] !== y.end[1])) return false;
  }
  return true;
}

// Room poses come from the ordered joins. Snapshot their values, including the
// endpoint of an adjustable passage, rather than relying on the Yard identity.
function snapshot(plan: Plan): Plan {
  return {
    ...plan,
    ids: plan.ids.slice(),
    links: plan.links.map(link => link.custom ? { ...link, end: [...link.end] } : link),
    furniture: plan.furniture?.map(move => ({ ...move })),
  };
}

function stage({ yard }: View): Phase {
  const progress = yard?.site?.progress;
  if (progress == null) return yard?.selection?.locked ? "anchor" : "choice";
  return progress < .68 ? "build" : "handoff";
}

const extension = (id: number) => id !== 1 && id !== 10 && id !== 13 && id !== 17;
function expansion(plan: Plan) {
  return plan.ids.some(extension) || !!plan.furniture?.some(m => !m.hidden && extension(m.source.room));
}

function currentPlan({ yard, count }: View, last?: AssemblyPlan) {
  if (yard) return yard.plan;
  return last?.sample && last.plan.ids.length === count ? last.plan : resolvePlan(count);
}

export function selectAssembly(state: View, pilotFailed: boolean, last?: AssemblyPlan): AssemblyPlan {
  const { yard } = state;
  const plan = currentPlan(state, last);
  const starter = !pilotFailed && usesPilot01(plan, yard);
  const placement = yard?.placement;
  const phase = stage(state);
  const hasExtra = expansion(plan);
  const needExtra = hasExtra || (!!yard?.site && extension(yard.site.room.id));
  // Placement is immutable. Construction progress is continuous in the welder
  // but changes the mounted geometry only at the handoff.
  if (last && last.starter === starter && last.placement === placement && last.phase === phase &&
      last.needExtra === needExtra && last.hasExtra === hasExtra && last.sample === !yard &&
      sameHull(last.plan, plan) && sameLayout(last.plan.furniture, plan.furniture)) return last;
  return {
    plan: snapshot(plan), starter, placement, phase, hasExtra, needExtra,
    building: phase === "build" || phase === "handoff", sample: !yard,
  };
}

export function assemblyChanges(next: AssemblyPlan, last?: AssemblyPlan) {
  const rooms = !last || next.starter !== last.starter || !sameHull(next.plan, last.plan);
  const furniture = !sameLayout(next.plan.furniture, last?.plan.furniture);
  const a = next.placement?.joint, b = last?.placement?.joint;
  const socket = a?.parent !== b?.parent || a?.entry !== b?.entry;
  const phase = next.phase !== last?.phase;
  return {
    rooms,
    crew: rooms || furniture,
    frame: rooms || socket || (phase && !(next.building && last?.building)),
    geometry: rooms || furniture || (next.building && (phase || socket)) || (!next.building && !!last?.building),
  };
}

export function frameFor(view: AssemblyPlan, hull: Equipment) {
  const { plan, placement } = view;
  if (!placement) return view.starter ? pilotFrame(hull) : hull;
  // Anchoring frames the longest permitted passage so that dragging the gap
  // does not move the camera.
  const p = view.phase === "anchor" ? place(plan, placement.out, placement.entry, 5) : placement;
  return layout({
    ...plan,
    rooms: plan.rooms.map(r => r.id === p.room.id ? p.room : r),
    ids: [...plan.ids, p.room.id],
  });
}

export function driveClearance(view: AssemblyPlan, hull: Equipment) {
  const { placement, plan, building } = view;
  if (!placement) return { thrust: hull.thrusters, blocked: hull.blocked };
  const occupied = placement.issue ? hull : layout(attach(plan, placement));
  // Invalid outlines block the exhaust only. The physical engine remains.
  const obstacle = !building && placement.issue ? spans({
    ...plan, ids: [placement.room.id], rooms: [placement.room], hasGallery: false,
    links: [placement.link, ...placement.additional],
  }) : undefined;
  const thrust = hull.thrusters.filter(t =>
    occupied.extension === hull.extension &&
    occupied.thrusters.some(n => n.x === t.x && n.y === t.y) &&
    (!obstacle || clearsHull(t, obstacle)),
  );
  return { thrust, blocked: building ? occupied.blocked : hull.blocked };
}
