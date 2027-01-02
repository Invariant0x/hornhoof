import * as T from "three";
import type { View } from "./foundry";
import { connect } from "./passage";
import { palette } from "./draw";
import { erect, survey } from "./frame";
import { layout, type Site } from "./layout";
import { clamp } from "./phase";
import { hologram } from "./hologram";
import { technician } from "./technician";

export { stage } from "./phase";
export { connect, type Bridge } from "./passage";
export type { Site } from "./layout";

/** Inputs use Blender XY; the construction geometry is local to the new room. */
export function construction(parent: T.Group) {
  const root = new T.Group();
  root.name = "Orbital assembly";
  let draw: ReturnType<typeof palette> | undefined;
  let plan: ReturnType<typeof layout> | undefined;
  const floor = hologram(root);
  const corridors = connect(parent);
  let key = "",
    progress: number | null = null,
    reduced = false,
    disposed = false;

  function update(site: Site | null, view?: View) {
    if (disposed) return;
    if (!site || (site.progress !== null && (!Number.isFinite(site.progress) || site.progress >= 1))) {
      root.removeFromParent();
      corridors.update([], false);
      return;
    }
    const {
      room: { id, x, y, w, d },
      from,
      to,
    } = site;
    let next = [id, x, y, w, d, site.room.turn, site.invalid, site.custom, ...from, ...to].join("/");
    if (site.additional) for (const b of site.additional) next += "/" + b.from + "/" + b.to + "/" + b.normal;
    const p = site.progress === null ? null : clamp(site.progress);
    const changed = next !== key;
    if (changed || !plan) {
      plan = layout(site);
      key = next;
      root.position.set(x, 0, -y);
      root.rotation.y = (plan.turn * Math.PI) / 2;
    }
    draw ??= palette(root);
    const active = !!root.parent;
    if (!active) parent.add(root);
    corridors.update(p === null ? [] : plan.bridges, true, view, p ?? 0);
    const lighting = draw.finishSurface;
    const dx = (view?.x ?? -36) - x,
      dz = (view?.z ?? 56) + y;
    const angle = root.rotation.y,
      c = Math.cos(angle),
      s = Math.sin(angle);
    lighting.view.set(c * dx - s * dz, s * dx + c * dz, view?.opening ?? 1);
    lighting.bounds.set(plan.width, plan.length, 0, 0);
    lighting.assembly.value = p ?? 0;
    if (p !== null) lighting.shadows?.bake(plan);
    if (!changed && active && progress === p && site.reduced === reduced) return;
    progress = p;
    reduced = site.reduced;
    draw.begin();
    floor.set(p === null ? plan : undefined, !!site.invalid);
    if (p === null) survey(draw, plan);
    else {
      erect(draw, plan, p);
      technician(draw, plan, p, reduced);
    }
    draw.finish();
  }

  function dispose() {
    if (disposed) return;
    disposed = true;
    root.removeFromParent();
    floor.dispose();
    corridors.dispose();
    draw?.dispose();
    draw = undefined;
    plan = undefined;
  }
  return { update, dispose };
}
