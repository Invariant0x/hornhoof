import { amber, at, between, offset, V, type Palette, type Vec } from "./draw";
import { ridge, weld } from "./frame";
import type { Layout } from "./layout";
import { ease } from "./phase";
import { reach } from "./pose";

const seam = ({ rim }: Layout, p: number) => at(rim.sample(rim.length * weld(p)), ridge + 0.106);

function arc(draw: Palette, layout: Layout, point: Vec, p: number, reduced: boolean) {
  const burn = ease(p, 0.415, 0.426) * (1 - ease(p, 0.796, 0.812));
  if (!burn) return;
  const intensity = reduced ? 0.39 : 0.83 + 0.034 * Math.sin(p * 131) + 0.019 * Math.sin(p * 71);
  draw.finishSurface.torch.set(point.x, point.y + 0.044, point.z, burn * intensity);
  draw.light.show(point, (reduced ? 0.43 : 1.14) * burn, intensity, 0xffffff);
  draw.lamp.place(point, 0.014, 0.033, 0.014, 0xe9faff);
  if (reduced) return;

  // Each spark starts at the previous torch position, not at the current
  // frame. There is no gravity, random state or frame-rate-dependent trail.
  for (let i = 0; i < 21; i++) {
    const tick = p * (142 + (i % 6) * 12) + i * 0.618;
    const age = tick % 1;
    const angle = i * 2.39996 + Math.floor(tick) * 0.71;
    const speed = (0.15 + 0.44 * ((i * 0.754) % 1)) * burn;
    const direction = new V(Math.cos(angle), 0.19 + (i % 8) * 0.158, Math.sin(angle)).normalize();
    const source = seam(layout, p - age / (142 + (i % 6) * 12));
    const size = (1 - age) * 0.017;
    draw.lamp.bar(
      offset(source, direction, Math.max(0, age - 0.154) * speed),
      offset(source, direction, age * speed),
      size,
      size,
      age < 0.4 ? 0xffefb3 : amber,
    );
  }
}

// The operator backs through the hatch at shoulder clearance, climbs clear of
// the header, then descends inside the new room before returning through it.
function transit({ oldPort, oldFace, join, normal }: Layout, p: number, face: Vec) {
  const hatch = at(oldPort, 0.507);
  const landing = offset(at(join, 0.507), normal, -0.54);
  if (p < 0.415) {
    const depart = ease(p, 0, 0.076);
    const travel = ease(p, 0.06, 0.287);
    const approach = between(offset(hatch, oldFace, 1.27 - 2.08 * depart), landing, travel);
    approach.y += (ridge - 0.124) * ease(p, 0.065, 0.236);
    return approach;
  }
  const inside = offset(at(join, ridge + 0.21), normal, -0.54);
  const down = between(inside, landing, ease(p, 0.842, 0.89));
  if (normal.dot(oldFace) > 0.999) {
    return between(down, offset(hatch, oldFace, 1.37), ease(p, 0.889, 0.985));
  }

  // The machine bay has a quarter-turn. Cross its jamb on the centreline,
  // then turn in place, clear of both jambs, before passing the outer gate.
  const corner = offset(at(join, hatch.y), normal, oldPort.dot(normal) - join.dot(normal));
  const center = between(offset(down, normal, -reach), corner, ease(p, 0.889, 0.927));
  center.lerp(offset(hatch, oldFace, 0.723), ease(p, 0.948, 0.985));
  return offset(center, face, reach);
}

export function course(site: Layout, p: number) {
  const { rim, oldFace, normal } = site;
  const travel = ease(p, 0.26, 0.405) * (1 - ease(p, 0.814, 0.844));
  const contact = seam(site, p);
  const s = weld(p) * rim.length;
  // A span wider than the tool's reach stops the body swinging backwards
  // when the nozzle follows a sharp corner in the rail.
  const along = rim.sample(s + 0.91).sub(rim.sample(s - 0.91)).normalize();
  const outward = new V(along.z, 0, -along.x);
  if (travel === 1) return { point: contact, face: outward };
  const heading = p < 0.415 ? oldFace : between(normal, oldFace, ease(p, 0.927, 0.948)).normalize();
  const point = between(transit(site, p, heading), contact, travel);
  return { point, face: between(heading, outward, travel).normalize() };
}

export function technician(draw: Palette, site: Layout, p: number, reduced: boolean) {
  if (p >= 0.985) return;
  const { point, face } = course(site, p);
  draw.suit.show(point, face, p, reduced);
  arc(draw, site, point, p, reduced);
}
