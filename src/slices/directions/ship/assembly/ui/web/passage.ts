import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { batch, V } from "./draw";
import { foundry, type Foundry, type View } from "./foundry";

type XY = readonly [number, number];
export type Bridge = { from: XY; to: XY; normal: XY; fromHalf?: number; toHalf?: number };

const black = 0x1d1b1d,
  rubber = 0x28262b,
  iron = 0x484449,
  steel = 0x676468;
const panel = 0x524c47,
  rail = 0x7d7a7f,
  copper = 0x9b5426,
  brass = 0xc6874a;
const warm = 0xffedd3,
  signal = 0xffc08a;
const sides = [-1, 1];

// Each layer uses four bounded instanced draw calls across the entire fleet.
// A per-instance transverse axis lets the GPU choose the far wall per passage.
function layer(root: T.Group, name: string, count: number, finish: Foundry) {
  const group = new T.Group();
  group.name = name;
  root.add(group);
  const body = batch(
    group,
    name + " structure",
    new RoundedBoxGeometry(1, 1, 1, 1, 0.036),
    finish.metal(),
    count * 72,
  );
  const trim = batch(group, name + " plates", new T.BoxGeometry(), finish.metal(), count * 480);
  const pipes = batch(
    group,
    name + " conduits",
    new T.CylinderGeometry(0.5, 0.5, 1, 12).rotateZ(Math.PI / 2),
    finish.metal(),
    count * 160,
  );
  const lamps = batch(group, name + " lights", new T.BoxGeometry(), finish.metal(), count * 72, 5);
  const parts = [body, trim, pipes, lamps];
  return {
    body,
    trim,
    pipes,
    lamps,
    group,
    section(center: T.Vector4, gap: number, side: number) {
      for (const item of parts) item.section(center, gap, side);
    },
    begin() {
      for (const item of parts) item.begin();
    },
    finish() {
      for (const item of parts) item.finish();
    },
    dispose() {
      group.removeFromParent();
      for (const item of parts) item.dispose();
    },
  };
}

type Layer = ReturnType<typeof layer>;

/** Local coordinates in metres: u across the threshold, v along the passage,
 * h above the Blender deck. Walkable clearance is |u| < 0.625, h in [0.09, 1.94]. */
function build(floor: Layer, wall: Layer, lid: Layer, { from, to, normal, fromHalf, toHalf }: Bridge) {
  const yaw = Math.atan2(normal[1], normal[0]);
  const rotation = new T.Quaternion().setFromAxisAngle(new V(0, 1, 0), yaw);
  const along = Math.cos(yaw),
    across = Math.sin(yaw);
  const at = (u: number, v: number, h: number) =>
    new V(from[0] + along * v + across * u, h, -from[1] - across * v + along * u);
  function plate(
    material: Layer["body"],
    u: number,
    v: number,
    h: number,
    width: number,
    depth: number,
    height: number,
    color: number,
    kind?: number,
  ) {
    material.place(at(u, v, h), depth, height, width, color, rotation, kind);
  }
  function bolt(material: Layer["pipes"], u: number, v: number, h: number, radius: number, thickness: number, color: number) {
    // Cylindrical bolt head normal to the wall (along u) or deck (vertical) via bar.
    material.bar(at(u - thickness / 2, v, h), at(u + thickness / 2, v, h), radius * 2, radius * 2, color);
  }

  const gap = Math.hypot(to[0] - from[0], to[1] - from[1]);
  // Recess through both skins. The original pilot port sits up to 29 cm
  // behind its nominal plane, so a shared sill must reach into that wall.
  const start = -0.36,
    end = gap + 0.24,
    mid = (start + end) / 2,
    length = end - start;
  const joined = gap < 0.4;
  // The docking plan supplies outside clearances. Preserve the full 1.25 m opening.
  const narrowFrom = fromHalf !== undefined && fromHalf < 0.8,
    narrowTo = toHalf !== undefined && toHalf < 0.8;
  const narrowJoint = joined && (narrowFrom || narrowTo);
  const center = new T.Vector4((from[0] + to[0]) / 2, -(from[1] + to[1]) / 2, across, along);
  floor.section(center, gap, 0);
  lid.section(center, gap, 2);
  const collar = joined ? floor : lid;
  const collars = joined
    ? ([[start, end, narrowJoint]] as const)
    : ([
        [start, 0.081, narrowFrom],
        [gap - 0.081, end, narrowTo],
      ] as const);

  // Continuous airtight under-deck pressure keel and sealed sub-floor plate.
  plate(floor.body, 0, mid, -0.291, narrowJoint ? 1.472 : 1.576, length - 0.02, 0.598, iron);
  plate(floor.body, 0, mid, -0.656, 1.292, length, 0.156, rubber);
  plate(floor.trim, 0, mid, 0.021, narrowJoint ? 1.42 : 1.442, length - 0.012, 0.046, black);

  // Continuous flat armored roof sealing airtight onto both chamfered shoulders.
  plate(lid.body, 0, mid, 2.272, 1.196, length - 0.014, 0.176, iron);
  plate(lid.trim, 0, mid, 2.369, 0.92, length - 0.028, 0.014, rubber);

  const tunnelMid = gap / 2,
    tunnelSpan = gap - 0.162;

  for (const s of sides) {
    // Under-floor steel keel rail and copper umbilical pipe run end to end.
    plate(floor.trim, s * 0.692, mid, -0.59, 0.078, length - 0.036, 0.152, steel);
    floor.pipes.bar(at(s * 0.652, start + 0.04, -0.605), at(s * 0.652, end - 0.04, -0.605), 0.044, 0.044, copper);

    wall.section(center, gap, s);
    if (!joined) {
      // Corridor gunwale, waist belt and pressure wall run strictly between the two collars
      // so no slanted shoulder or wall end protrudes into either room above the 2.184 m aperture.
      plate(floor.body, s * 0.744, tunnelMid, 0.021, 0.114, tunnelSpan - 0.012, 0.976, rubber);
      plate(floor.body, s * 0.738, tunnelMid, 0.53, 0.144, tunnelSpan - 0.004, 0.084, steel);
      plate(floor.trim, s * 0.77, tunnelMid, 0.573, 0.032, tunnelSpan - 0.016, 0.012, copper);
      plate(floor.trim, s * 0.674, tunnelMid, 0.052, 0.028, tunnelSpan - 0.008, 0.024, copper);
      plate(floor.trim, s * 0.684, tunnelMid, 0.165, 0.018, tunnelSpan - 0.024, 0.185, black);

      // Vertical pressure wall sits cleanly above the waist belt (y = 0.576..2.044) so no fin
      // ever pokes through the octagonal roof shoulder when the roof is closed.
      plate(wall.body, s * 0.754, tunnelMid, 1.31, 0.104, tunnelSpan - 0.014, 1.468, rubber);
      // Chamfered upper pressure shoulder spans only the exterior gap between hulls
      // (stopping outside any narrow aft-01 collar so |u| <= 0.740 holds at port 1.0).
      const shLo = narrowFrom ? 0.083 : 0.01,
        shHi = gap - (narrowTo ? 0.083 : 0.01);
      wall.body.bar(
        at(s * 0.768, (shLo + shHi) / 2, 2.015),
        at(s * 0.558, (shLo + shHi) / 2, 2.312),
        0.108,
        shHi - shLo,
        steel,
      );
      wall.trim.bar(at(s * 0.728, tunnelMid, 2.008), at(s * 0.538, tunnelMid, 2.275), 0.036, tunnelSpan - 0.012, rubber);
      plate(wall.trim, s * 0.782, tunnelMid, 1.988, 0.078, tunnelSpan - 0.016, 0.036, copper);
      plate(wall.trim, s * 0.562, tunnelMid, 2.33, 0.058, tunnelSpan - 0.016, 0.042, copper);
      plate(wall.trim, s * 0.686, tunnelMid, 2.092, 0.046, tunnelSpan - 0.018, 0.088, black);
      // Machined laminated cross-section cap (finish 4): rides along the low near-wall cut
      // on extended corridors and hides automatically on uncut full-height walls.
      plate(wall.trim, s * 0.742, tunnelMid, 2.336, 0.158, tunnelSpan - 0.02, 0.054, steel, 4);
      plate(wall.trim, s * 0.752, tunnelMid, 2.336, 0.028, tunnelSpan - 0.028, 0.064, copper, 4);
      // Recessed interior lower wainscot channel below the bulkhead plate (y = 0.594..0.666).
      plate(wall.trim, s * 0.692, tunnelMid, 0.63, 0.032, tunnelSpan - 0.02, 0.072, iron);
    } else {
      // Flush joint interior scuff strip below the near-wall cutaway height (y < 0.581).
      plate(wall.trim, s * 0.635, mid, 0.157, 0.012, length - 0.04, 0.166, black);
    }
  }

  // Flush joint has a single shared octagonal docking doorway. Long passages
  // lock into both hulls with twin bolted octagonal pressure collars.
  for (const [lo, hi, narrow] of collars) {
    const v = (lo + hi) / 2,
      d = hi - lo;
    // Heavy machined threshold plate + recessed compression seal strip (< 0.09 m clear).
    plate(floor.body, 0, v, 0.051, 1.284, d, 0.04, panel, 2);
    plate(floor.trim, 0, v, 0.072, 0.94, 0.052, 0.01, rubber);
    // Lintel stays cleanly below the 2.184 m hull aperture cutaway plane (top at 2.180 m).
    plate(collar.body, 0, v, 2.133, narrow ? 1.38 : 1.41, d, 0.094, black);
    // Roof-level collar armor belongs to lid so it seals when closed and clears cleanly in cutaway.
    plate(lid.body, 0, v, 2.356, 1.16, d, 0.106, steel);
    plate(lid.trim, 0, v, 2.418, 0.92, d * 0.78, 0.016, panel, 2);
    for (const s of sides) {
      const jamb = joined ? floor : wall;
      wall.section(center, gap, s);
      if (joined || narrow) {
        // Exterior upper shoulder seals the collar when the roof is closed and hides with lid.
        lid.body.bar(
          at(s * (narrow ? 0.704 : 0.768), v, 2.045),
          at(s * 0.558, v, 2.312),
          narrow ? 0.072 : 0.104,
          d - 0.018,
          steel,
        );
      }
      // Lower jamb bulkhead shoe and pressure-seal cap (stops at y = 0.606 below upper jamb).
      plate(floor.body, s * (narrow ? 0.691 : 0.735), v, 0.231, narrow ? 0.096 : 0.184, d, 0.75, iron);
      plate(floor.trim, s * (narrow ? 0.691 : 0.733), v, 0.614, narrow ? 0.092 : 0.138, d * 0.82, 0.014, black);
      plate(floor.lamps, s * (narrow ? 0.691 : 0.733), v, 0.628, 0.026, d * 0.36, 0.012, signal);
      plate(floor.trim, s * 0.538, v, 0.072, 0.118, d - 0.028, 0.014, copper);
      for (const t of [-1, 0, 1]) {
        const x = v + t * d * 0.24;
        floor.trim.bar(at(s * 0.482, x - 0.024, 0.08), at(s * 0.594, x + 0.024, 0.08), 0.008, 0.026, black);
      }
      // Upper octagonal port jamb (0.636..2.084 m), recessed rubber gasket, and inset copper miter.
      plate(jamb.body, s * (narrow ? 0.692 : 0.726), v, 1.36, narrow ? 0.094 : 0.14, d, 1.448, steel);
      plate(jamb.trim, s * (narrow ? 0.644 : 0.66), v, 1.334, narrow ? 0.02 : 0.026, d * 0.72, 1.35, rubber);
      plate(jamb.lamps, s * (narrow ? 0.633 : 0.637), v, 1.545, 0.012, 0.042, 0.42, warm);
      // Inset copper shoulder miter by 12 mm at both v ends to eliminate coplanar z-fighting with lintel/jamb.
      jamb.body.bar(at(s * 0.68, v, 2.0), at(s * 0.53, v, 2.115), 0.072, d - 0.024, copper);
      plate(jamb.trim, s * (narrow ? 0.642 : 0.653), v, 1.616, narrow ? 0.02 : 0.026, 0.116, 0.63, black);
      plate(jamb.trim, s * (narrow ? 0.637 : 0.642), v, 1.21, narrow ? 0.018 : 0.022, 0.142, 0.064, brass);
      // Cylindrical locking latch pins and recessed grab handle on the port jamb (|u| > 0.625).
      bolt(jamb.pipes, s * (narrow ? 0.64 : 0.646), v, 0.92, 0.018, narrow ? 0.018 : 0.022, steel);
      bolt(jamb.pipes, s * (narrow ? 0.64 : 0.646), v, 1.84, 0.018, narrow ? 0.018 : 0.022, steel);
      jamb.pipes.bar(at(s * (narrow ? 0.64 : 0.646), v, 1.245), at(s * (narrow ? 0.64 : 0.646), v, 1.415), 0.02, 0.02, brass);
      for (const edge of [lo, hi]) {
        plate(jamb.trim, s * (narrow ? 0.692 : 0.708), edge, 1.28, narrow ? 0.076 : 0.084, 0.026, 1.24, rubber);
        plate(jamb.lamps, s * (narrow ? 0.688 : 0.701), edge, 1.794, narrow ? 0.032 : 0.036, 0.032, 0.132, signal);
        // Exterior flange clamping bolts around the docking collar ring.
        for (const h of [0.82, 1.32, 1.82]) {
          bolt(jamb.pipes, s * (narrow ? 0.73 : 0.808), edge, h, 0.017, narrow ? 0.018 : 0.026, rail);
        }
      }
    }
    plate(collar.lamps, 0, v, 2.078, 0.54, 0.082, 0.012, warm);
  }
  if (joined) return;

  const span = gap - 0.162;
  // Match deck 24: broad transverse tread leaves, paired bronze runners,
  // pressure grilles, bolted bulkhead panels and light standards at 1.339 m pitch.
  const bays = Math.max(1, Math.floor(span / 1.339) + 1);
  const stepV = span / bays;

  for (let i = 0; i < bays; i++) {
    const v = 0.081 + (i + 0.5) * stepV;
    const bayLo = 0.081 + i * stepV;
    const bayHi = bayLo + stepV;

    // Pressed anti-slip transverse deck tread plate + bolted edge clamps.
    plate(floor.trim, 0, v, 0.051, 1.316, stepV - 0.018, 0.03, 0x74695c, 1);
    plate(floor.trim, 0, v, -0.737, 1.306, 0.1, 0.062, steel);
    plate(lid.trim, 0, v, 2.389, 0.86, stepV - 0.114, 0.024, panel, 2);

    for (const s of sides) {
      // Paired copper wear runners and recessed tie-down tracks.
      plate(floor.trim, s * 0.517, v, 0.071, 0.048, stepV * 0.916, 0.024, copper);
      if (stepV >= 0.42) {
        plate(floor.trim, s * 0.574, v, 0.069, 0.044, stepV - 0.072, 0.018, black);
        for (const off of [-0.35, 0.35]) {
          plate(floor.trim, s * 0.41, v + stepV * off, 0.071, 0.054, 0.086, 0.012, steel);
          plate(floor.trim, s * 0.41, v + stepV * off, 0.078, 0.022, 0.044, 0.004, rubber);
        }
      }

      wall.section(center, gap, s);

      // Exterior continuous armored hull cladding (lower + upper) with recessed panel seams & bolts.
      plate(floor.trim, s * 0.806, v, 0.06, 0.018, stepV - 0.056, 0.89, panel, 2);
      const foot = (i % 2 ? -1 : 1) * (stepV / 2 - 0.044);
      floor.trim.bar(at(s * 0.82, v - foot, -0.27), at(s * 0.82, v + foot, 0.24), 0.068, 0.018, rail);
      plate(floor.trim, s * 0.81, v, -0.37, 0.028, stepV * 0.48, 0.098, black);
      plate(floor.lamps, s * 0.823, v, -0.37, 0.011, stepV * 0.31, 0.038, warm);

      plate(wall.trim, s * 0.808, v, 1.3, 0.018, stepV - 0.056, 1.36, panel, 2);
      plate(wall.trim, s * 0.816, v, 1.68, 0.014, stepV * 0.82, 0.21, black);
      plate(wall.lamps, s * 0.824, v, 1.702, 0.01, stepV * 0.5, 0.048, warm);
      // Exterior pressurized umbilical pipe along the waist belt with end clamps.
      wall.pipes.bar(at(s * 0.82, bayLo + 0.05, 0.62), at(s * 0.82, bayHi - 0.05, 0.62), 0.036, 0.036, steel);
      for (const endPos of [bayLo + 0.08, bayHi - 0.08]) {
        plate(wall.trim, s * 0.816, endPos, 0.62, 0.032, 0.036, 0.056, copper);
      }

      // Interior recessed architectural bulkhead plate behind the fixtures (zero overlap).
      plate(wall.trim, s * 0.695, v, 1.33, 0.022, stepV - 0.104, 1.32, 0x674f38, 2);

      // Freestanding light standard at bay center, cleanly seated on the floor pedestal
      // with split lower/upper sections matching the near-wall cutaway height.
      if (stepV >= 0.42) {
        plate(floor.trim, s * 0.674, v, 0.118, 0.084, 0.24, 0.132, black);
        plate(floor.body, s * 0.676, v, 0.365, 0.076, 0.168, 0.404, iron);
        for (const side of sides) {
          bolt(floor.pipes, s * 0.642, v + side * 0.088, 0.118, 0.014, 0.024, steel);
        }
        plate(wall.body, s * 0.676, v, 1.023, 0.076, 0.168, 0.916, iron);
        plate(wall.body, s * 0.696, v, 1.69, 0.116, 0.268, 0.398, rubber);
        plate(wall.trim, s * 0.684, v, 1.898, 0.104, 0.274, 0.028, steel);
        plate(wall.trim, s * 0.684, v, 1.482, 0.098, 0.274, 0.026, copper);
        plate(wall.lamps, s * 0.636, v, 1.715, 0.018, 0.194, 0.224, 0xffe4ca);
        for (const edge of sides) {
          plate(wall.lamps, s * 0.65, v + 0.136 * edge, 1.715, 0.02, 0.008, 0.184, 0xffe4ca);
        }
        // Vertical power conduit from lamp head up into the chamfer valance.
        wall.pipes.bar(at(s * 0.69, v, 1.89), at(s * 0.69, v, 2.08), 0.028, 0.028, steel);

        // Pressurized cylindrical conduits run on EITHER side of the lamp pillar,
        // terminating into bolted couplings rather than piercing the pillar.
        const segs: readonly (readonly [number, number])[] =
          stepV > 0.56
            ? [
                [bayLo + 0.055, v - 0.095],
                [v + 0.095, bayHi - 0.055],
              ]
            : [];
        for (const [aV, bV] of segs) {
          if (bV - aV < 0.06) continue;
          wall.pipes.bar(at(s * 0.664, aV, 0.765), at(s * 0.664, bV, 0.765), 0.032, 0.032, iron);
          wall.pipes.bar(at(s * 0.658, aV, 0.825), at(s * 0.658, bV, 0.825), 0.022, 0.022, brass);
          const midSeg = (aV + bV) / 2;
          plate(wall.trim, s * 0.666, midSeg, 0.795, 0.038, 0.034, 0.104, black);
        }

        // Flanking recessed environmental louvers and cylindrical EVA tie-down grab bar.
        if (stepV > 0.74) {
          const ventV = v - stepV * 0.295;
          plate(wall.trim, s * 0.674, ventV, 1.18, 0.032, 0.19, 0.23, black);
          for (const off of [-1, 0, 1]) {
            plate(wall.trim, s * 0.654, ventV, 1.18 + 0.048 * off, 0.014, 0.152, 0.018, steel);
          }
          const cleatV = v + stepV * 0.295;
          plate(wall.trim, s * 0.674, cleatV, 1.18, 0.028, 0.135, 0.25, iron);
          plate(wall.trim, s * 0.658, cleatV, 1.18, 0.018, 0.082, 0.19, rubber);
          wall.pipes.bar(at(s * 0.646, cleatV, 1.11), at(s * 0.646, cleatV, 1.25), 0.02, 0.02, brass);
          for (const yPin of [1.085, 1.275]) {
            bolt(wall.pipes, s * 0.656, cleatV, yPin, 0.014, 0.022, steel);
          }
        }
      } else {
        // Compact bay: continuous pressurized conduits across the narrow bulkhead.
        wall.pipes.bar(at(s * 0.664, bayLo + 0.04, 0.765), at(s * 0.664, bayHi - 0.04, 0.765), 0.032, 0.032, iron);
        wall.pipes.bar(at(s * 0.658, bayLo + 0.04, 0.825), at(s * 0.658, bayHi - 0.04, 0.825), 0.022, 0.022, brass);
      }

      // Recessed overhead soffit valance and warm cove strip light.
      plate(wall.trim, s * 0.674, v, 2.055, 0.056, stepV * 0.76, 0.1, black);
      if (i % 2 === 0) plate(wall.lamps, s * 0.645, v, 2.022, 0.024, stepV * 0.46, 0.024, warm);

      // Exterior roof radiator fins, brass spine tie-down and bolted deck seams.
      plate(lid.trim, s * 0.41, v, 2.404, 0.038, stepV * 0.52, 0.014, brass);
      plate(lid.trim, s * 0.18, v, 2.402, 0.28, stepV * 0.48, 0.012, rubber);
      for (const t of [-1, 0, 1]) {
        plate(lid.trim, s * 0.18 + t * 0.074, v, 2.411, 0.044, stepV * 0.43, 0.014, steel);
      }
    }

    if (i === 0) continue;
    const rib = bayLo;
    // Heavy octagonal structural frame rib between bays (seamless floor -> wall -> chamfer -> roof).
    plate(lid.body, 0, rib, 2.368, 1.164, 0.116, 0.116, steel);
    for (const s of sides) {
      plate(floor.trim, s * 0.74, rib, 0.035, 0.172, 0.1, 1.07, steel);
      wall.section(center, gap, s);
      plate(wall.trim, s * 0.75, rib, 1.305, 0.146, 0.098, 1.47, steel);
      plate(wall.trim, s * 0.668, rib, 1.305, 0.044, 0.084, 1.43, iron);
      plate(wall.trim, s * 0.74, rib, 2.336, 0.178, 0.148, 0.072, rail, 4);
      wall.trim.bar(at(s * 0.776, rib, 2.018), at(s * 0.548, rib, 2.348), 0.112, 0.106, steel);
      // Exterior bolted rib lugs.
      bolt(wall.pipes, s * 0.822, rib, 0.95, 0.018, 0.026, copper);
      bolt(wall.pipes, s * 0.822, rib, 1.75, 0.018, 0.026, copper);
    }
  }

  // Recessed floor pressure-equalization grilles with brass louvers (< 0.09 m clear).
  if (span > 0.622) {
    for (const u of span > 1.65 ? [-0.324, 0.324] : [0]) {
      const v = gap / 2 + span * u;
      plate(floor.trim, 0, v, 0.067, 0.916, 0.174, 0.013, black);
      for (const sign of sides) plate(floor.trim, 0, v + sign * 0.089, 0.076, 0.934, 0.026, 0.016, copper);
      for (let n = -2; n <= 2; n++) {
        const x = n * 0.184;
        floor.trim.bar(
          at(x - 0.045, v + 0.011, 0.074),
          at(x + 0.045, v - 0.011, 0.074),
          0.013,
          0.119,
          copper,
        );
      }
    }
  }
}

function frame(root: T.Group, capacity: number) {
  const finish = foundry(true);
  const floor = layer(root, "Passage deck", capacity, finish);
  const lid = layer(root, "Passage roof", capacity, finish);
  const wall = layer(root, "Passage walls", capacity, finish);
  return {
    capacity,
    draw(bridges: readonly Bridge[]) {
      floor.begin();
      lid.begin();
      wall.begin();
      for (const bridge of bridges) build(floor, wall, lid, bridge);
      wall.finish();
      floor.finish();
      lid.finish();
    },
    cover(roofOpen: boolean, view?: View, progress = 1) {
      const opening = view?.opening ?? (roofOpen ? 1 : 0);
      finish.view.set(view?.x ?? -32, view?.z ?? 58, opening);
      finish.assembly.value = progress;
      lid.group.visible = opening < 0.999;
    },
    dispose() {
      floor.dispose();
      lid.dispose();
      wall.dispose();
      finish.dispose();
    },
  };
}

export function connect(parent: T.Group) {
  const root = new T.Group();
  root.name = "Docking passages";
  let geometry: ReturnType<typeof frame> | undefined;
  let previous: number[] = [];
  let disposed = false;

  function update(bridges: readonly Bridge[], roofOpen: boolean, view?: View, progress = 1) {
    if (disposed) return;
    if (!bridges.length) {
      root.removeFromParent();
      return;
    }
    // Compare values, not the array identity. Opening the roof or moving
    // the camera never reallocates geometry or uploads instance transforms.
    const changed =
      previous.length !== bridges.length * 6 ||
      bridges.some((b, index) => {
        const i = index * 6;
        return (
          b.from[0] !== previous[i] ||
          b.from[1] !== previous[i + 1] ||
          b.to[0] !== previous[i + 2] ||
          b.to[1] !== previous[i + 3] ||
          b.normal[0] !== previous[i + 4] ||
          b.normal[1] !== previous[i + 5]
        );
      });
    if (!geometry || geometry.capacity < bridges.length) {
      geometry?.dispose();
      geometry = frame(root, Math.max(4, 2 ** Math.ceil(Math.log2(bridges.length))));
    }
    if (changed) {
      geometry.draw(bridges);
      previous = bridges.flatMap((b) => [...b.from, ...b.to, ...b.normal]);
    }
    if (!root.parent) parent.add(root);
    geometry.cover(roofOpen, view, progress);
  }

  function dispose() {
    disposed = true;
    geometry?.dispose();
    geometry = undefined;
    root.removeFromParent();
  }
  return { update, dispose };
}
