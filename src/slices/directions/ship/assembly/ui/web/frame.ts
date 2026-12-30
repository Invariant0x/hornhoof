import {
  amber,
  at,
  between,
  black,
  brass,
  graphite,
  ice,
  offset,
  steel,
  V,
  type Palette,
  type Vec,
} from "./draw";
import type { Layout, Entrance } from "./layout";
import { clamp, ease, handoff } from "./phase";

export const ridge = 2.37;
export const weld = (p: number) => ease(p, 0.415, 0.81);

function mixHex(a: number, b: number, t: number) {
  const f = clamp(t);
  const r = Math.round(((a >> 16) & 255) * (1 - f) + ((b >> 16) & 255) * f);
  const g = Math.round(((a >> 8) & 255) * (1 - f) + ((b >> 8) & 255) * f);
  const bl = Math.round((a & 255) * (1 - f) + (b & 255) * f);
  return (r << 16) | (g << 8) | bl;
}

export function survey({ ghost, lamp }: Palette, { rim, doors }: Layout) {
  for (const { a, b, span } of rim.spans) {
    ghost.bar(a, b, 0.054, 0.063, ice);
    ghost.bar(at(a, ridge), at(b, ridge), 0.041, 0.044, 0x78b6d5);
    ghost.bar(a, at(a, ridge), 0.03, 0.03, 0x5d92b0);
    if (span > 1.1) {
      const end = Math.min(0.38 / span, 0.25);
      lamp.bar(a, between(a, b, end), 0.054, 0.061, 0xb4f0fb);
      lamp.bar(b, between(b, a, end), 0.054, 0.061, 0xb4f0fb);
    }
  }
  // A small deck chevron reveals the module's orientation even on a
  // symmetrical floor plan. It is removed when welding starts.
  ghost.bar(new V(-0.29, 0.036, -0.314), new V(0.216, 0.036, 0), 0.042, 0.094, 0xe6faff);
  ghost.bar(new V(0.216, 0.036, 0), new V(-0.29, 0.036, 0.314), 0.042, 0.094, 0xe6faff);
  for (const { rails, gate } of doors) {
    for (const { a, b } of rails) ghost.bar(a, b, 0.085, 0.078, amber);
    for (const { a, b } of gate.spans) lamp.bar(a, b, 0.046, 0.046, amber);
  }
}

function airlock({ solid, trim, lamp, pin }: Palette, { gate, oldFace }: Entrance, p: number) {
  const engage = ease(p, 0.01, 0.085);
  const test = ease(p, 0.82, 0.973);
  const seal = p < 0.82 ? amber : p < 0.94 ? ice : 0x8af3c6;
  const collar = 1 - ease(p, 0.961, 0.995);
  if (collar <= 0.001) return;
  for (const [index, { a, b, start, span }] of gate.spans.entries()) {
    // Multi-layered pressure seal ring sits on the closed hatch until pressure check passes.
    const near = offset(a, oldFace, -0.148),
      far = offset(b, oldFace, -0.148);
    solid.bar(near, far, 0.168 * collar, 0.186 * collar, graphite);
    const gasketA = offset(near, oldFace, 0.075),
      gasketB = offset(far, oldFace, 0.075);
    trim.bar(gasketA, gasketB, 0.194 * collar, 0.038 * collar, black);
    const flangeA = offset(near, oldFace, -0.074),
      flangeB = offset(far, oldFace, -0.074);
    trim.bar(flangeA, flangeB, 0.132 * collar, 0.032 * collar, steel);
    // Mechanical docking clamp dogs lock across the octagonal port flange.
    if (span > 0.35 && engage > 0.05) {
      const mid = between(near, far, 0.5);
      const dog = offset(mid, oldFace, -0.045 - 0.038 * engage);
      trim.place(dog, 0.095 * collar, 0.095 * collar, 0.095 * collar, index % 2 ? brass : steel);
      pin.place(offset(dog, oldFace, -0.048 * collar), 0.032 * collar, 0.032 * collar, 0.032 * collar, 0x9c9288);
    }
    const x = offset(near, oldFace, -0.098),
      y = offset(far, oldFace, -0.098);
    lamp.bar(x, y, 0.024 * collar, 0.024 * collar, p < 0.82 ? seal : 0x355263);
    if (test > 0) {
      lamp.bar(
        x,
        between(x, y, clamp((test * gate.length - start) / span)),
        0.048 * collar,
        0.048 * collar,
        seal,
      );
    }
  }
}

function deck(
  { solid, lamp, skin, trim, pin, pipe }: Palette,
  { floor, join, normal, link, depth, corners }: Layout,
  p: number,
) {
  const line = handoff(p);
  if (line > 0.06) return;
  // Anchor beam locks into the port, telescopic spine extends with hydraulic actuators,
  // then transverse ribs and bolted anti-slip deck plates unfold sequentially.
  const delay = link.length > 0.05 ? 0.046 : 0;
  const spineFrac = clamp((p - 0.068 - delay) / 0.186);
  const covered = Math.min(spineFrac, clamp((p - delay - 0.145) / 0.21));
  if (line < -0.18 && covered > 0.01) skin.show(join, normal, corners, covered * depth);
  if (line < -0.29) {
    const near = floor[0]!,
      far = floor[floor.length - 1]!;
    const start = at(between(near.a, near.b, 0.5), -0.377);
    const finish = at(between(far.a, far.b, 0.5), -0.377);
    const base = at(join, -0.301);
    const anchor = ease(p, 0.014 + delay, 0.078 + delay);
    if (anchor > 0) {
      const tip = between(base, start, anchor);
      solid.bar(base, tip, 0.193, 0.293, steel);
      trim.bar(at(base, -0.205), at(tip, -0.205), 0.036, 0.312, black);
    }
    const side = new V(normal.z, 0, -normal.x);
    if (spineFrac > 0) {
      const end = between(start, finish, spineFrac);
      solid.bar(start, end, 0.17, 0.36, black);
      for (const s of [-0.165, 0.165]) {
        solid.bar(offset(start, side, s), offset(end, side, s), 0.18, 0.087, brass);
      }
      // Dual cylindrical telescopic drive rods under the central spine.
      for (const s of [-0.092, 0.092]) {
        pipe.bar(
          at(offset(start, side, s), -0.495),
          at(offset(end, side, s), -0.495),
          0.044,
          0.044,
          steel,
        );
      }
    }
  }
  for (const { a, b, step, fraction } of floor) {
    const start = 0.084 + delay + fraction * 0.188;
    const rail = ease(p, start, start + 0.082);
    if (!rail) continue;
    const mid = between(a, b, 0.5);
    if (line < -0.28) {
      const left = between(mid, a, rail),
        right = between(mid, b, rail);
      solid.bar(at(left, -0.357), at(right, -0.357), 0.164, 0.133, steel);
      solid.bar(at(left, -0.249), at(right, -0.249), 0.073, 0.205, black);
      if (rail < 0.99) {
        pipe.bar(at(left, -0.452), at(right, -0.452), 0.036, 0.036, brass);
      }
      for (const f of [0.14, 0.86]) {
        const pad = at(between(left, right, f), -0.418);
        solid.place(pad, 0.205, 0.15, 0.205, brass);
        trim.place(at(pad, -0.495), 0.165, 0.022, 0.165, black);
      }
    }
    const plate = ease(p, start + 0.046, start + 0.136);
    if (plate) {
      const left = between(mid, a, plate),
        right = between(mid, b, plate);
      solid.bar(at(left, -0.085), at(right, -0.085), 0.205, step - 0.013, graphite);
      // Each telescopic leaf unfolds from the central spine with pressed treads,
      // bolted locking straps, recessed perimeter hazard strips and anchor pins.
      for (const end of [left, right]) {
        const side = new V().subVectors(mid, end);
        const half = side.length();
        if (half < 0.025) continue;
        side.normalize();
        const edge = offset(end, side, Math.min(0.181, half * 0.22));
        const inner = offset(mid, side, -Math.min(0.071, half * 0.12));
        const parts = Math.max(1, Math.ceil(a.distanceTo(b) / 2.64));
        for (let i = 0; i < parts; i++) {
          const u = between(edge, inner, (i + 0.01) / parts);
          const v = between(edge, inner, (i + 0.99) / parts);
          trim.bar(at(u, 0.027), at(v, 0.027), 0.038, step * 0.908, 0x645444, 1);
        }
        trim.bar(at(inner, 0.028), at(mid, 0.028), 0.031, step - 0.015, 0x2b2929);
        if (half < 0.21) continue;
        const channel = offset(edge, side, -0.069);
        trim.bar(
          at(offset(channel, side, -0.052), 0.03),
          at(offset(channel, side, 0.05), 0.03),
          0.024,
          step - 0.028,
          black,
        );
        trim.bar(
          at(offset(channel, side, -0.029), 0.044),
          at(offset(channel, side, 0.027), 0.044),
          0.013,
          step - 0.046,
          brass,
          6,
        );
        // Countersunk locking rivets along the spine seam and outer edge strap.
        pin.place(at(offset(mid, side, -0.041), 0.049), 0.032, 0.014, 0.032, 0x8a8178);
        pin.place(at(offset(edge, side, 0.045), 0.05), 0.028, 0.014, 0.028, 0x8a8178);
        if (half > 0.62) {
          const latch = offset(edge, side, 0.256);
          trim.bar(at(latch, 0.051), at(offset(latch, side, 0.138), 0.051), 0.014, 0.044, black);
          trim.bar(
            at(offset(latch, side, 0.012), 0.058),
            at(offset(latch, side, 0.125), 0.058),
            0.009,
            0.016,
            steel,
          );
          pin.place(at(offset(latch, side, 0.07), 0.062), 0.024, 0.01, 0.024, brass);
        }
      }
    }
    if (rail < 1) lamp.place(at(mid, -0.024), 0.086, 0.095, 0.086, amber);
  }
}

function upright(draw: Palette, base: Vec, top: number, line: number) {
  if (top <= Math.max(0.046, line)) return;
  const { solid, trim, lamp, pin, pipe } = draw;
  const bot = Math.max(line, -0.37);
  // Flanged H-column core + recessed dark web ribs for true structural depth.
  solid.bar(at(base, bot), at(base, top), 0.146, 0.156, 0x675f58);
  trim.bar(at(base, Math.max(line, 0.05)), at(base, top - 0.06), 0.168, 0.048, black);
  // Internal telescopic lift cylinder visible until the column locks at ridge height.
  if (top < ridge - 0.03 && top > line + 0.22) {
    pipe.bar(at(base, Math.max(line, 0.24)), at(base, top - 0.02), 0.064, 0.064, steel);
  }
  // Top structural node cap with dual locking pins and positioning beacon.
  solid.place(at(base, top - 0.027), 0.261, 0.186, 0.262, black);
  trim.place(at(base, top + 0.055), 0.207, 0.045, 0.208, 0x686361);
  for (const d of [-1, 1]) {
    pin.place(at(base, top + 0.086).add(new V(d * 0.064, 0, d * 0.064)), 0.033, 0.019, 0.033, 0x9b8b82);
  }
  lamp.place(at(base, top + 0.083), 0.051, 0.012, 0.021, 0xffc280);
  // Bolted deck-sill base gusset shoe with four corner anchor bolts.
  if (top > 0.42 && line < 0.29) {
    solid.place(at(base, 0.197), 0.244, 0.318, 0.236, graphite);
    trim.place(at(base, 0.064), 0.292, 0.032, 0.284, black);
    trim.place(at(base, 0.344), 0.254, 0.052, 0.248, steel);
    trim.place(at(base, 0.228), 0.256, 0.053, 0.25, brass);
    for (const sx of [-0.112, 0.112]) {
      for (const sz of [-0.108, 0.108]) {
        pin.place(at(base, 0.084).add(new V(sx, 0, sz)), 0.026, 0.018, 0.026, steel);
      }
    }
  }
  // Upper locking collar and vertical hydraulic riser conduit once column passes mid-height.
  if (top > 1.15 && line < top - 0.269) {
    trim.place(at(base, top - 0.341), 0.178, 0.046, 0.186, brass);
    trim.place(at(base, top - 0.271), 0.194, 0.079, 0.196, black);
    const conduitLo = Math.max(line, 0.36);
    if (top - 0.32 > conduitLo + 0.12) {
      pipe.bar(
        at(base, conduitLo).add(new V(0.084, 0, 0.084)),
        at(base, top - 0.32).add(new V(0.084, 0, 0.084)),
        0.024,
        0.024,
        steel,
      );
    }
  }
}

// Raise masts first with perimeter safety barriers on open sills, weld the upper truss,
// then slide tiered wall panels and interior utility equipment smoothly into place.
function walls(draw: Palette, { girders, rim, link, doors, join, normal, depth }: Layout, p: number) {
  const { solid, lamp, trim, pipe, pin } = draw;
  const line = handoff(p);
  if (line > ridge + 0.09) return;
  const front = weld(p);
  const delay = link.length > 0.05 ? 0.046 : 0;
  const height = (dist: number) => {
    const t = p - 0.182 * dist - delay;
    return 0.34 * ease(t, 0.148, 0.202) + (ridge - 0.34) * ease(t, 0.202, 0.338);
  };
  for (const [index, g] of girders.entries()) {
    const { a, b, far, near, outward, fraction } = g;
    const bayLength = a.distanceTo(b);
    const start = 0.16 + Math.min(near, far) * 0.182 + delay;
    const extension = ease(p, start, start + 0.064);
    if (!extension) continue;
    const left = near < far ? a : b,
      right = between(left, near < far ? b : a, extension);
    const leftTop = height(near),
      rightTop = height(far);
    const top = Math.min(leftTop, rightTop);
    if (extension > 0.61) {
      upright(draw, a, leftTop, line);
      if (!girders[index + 1] || girders[index + 1]!.a.distanceToSquared(b) > 0.0001)
        upright(draw, b, rightTop, line);
    }

    const span = (y: number, inset = 0) =>
      [offset(at(a, y), outward, inset), offset(at(b, y), outward, inset)] as const;

    // Lower deck sill, exterior umbilical pipe with clamping brackets, and work-lights.
    if (line < 0.28) {
      solid.bar(at(left, -0.092), at(right, -0.092), 0.557, 0.179, black);
      solid.bar(at(left, 0.219), at(right, 0.219), 0.073, 0.169, 0x716457);
      trim.bar(
        at(offset(left, outward, 0.085), 0.186),
        at(offset(right, outward, 0.085), 0.186),
        0.044,
        0.018,
        brass,
      );
      pipe.bar(
        at(offset(left, outward, 0.106), -0.225),
        at(offset(right, outward, 0.106), -0.225),
        0.07,
        0.07,
        black,
      );
      pipe.bar(
        at(offset(left, outward, 0.106), -0.145),
        at(offset(right, outward, 0.106), -0.145),
        0.032,
        0.032,
        brass,
      );
      if (extension > 0.99) {
        const midPt = between(a, b, 0.5);
        const foot = offset(midPt, outward, 0.098);
        const dir = new V().subVectors(b, a).normalize();
        // Pipe clamping brackets on exterior sill.
        for (const frac of [0.22, 0.78]) {
          const clampPos = offset(between(a, b, frac), outward, 0.106);
          trim.place(at(clampPos, -0.19), 0.056, 0.165, 0.056, steel);
        }
        const socket = offset(foot, outward, -0.211);
        const halfSock = Math.min(0.22, bayLength * 0.34);
        const halfLamp = halfSock * 0.76;
        trim.bar(
          at(offset(socket, dir, -halfSock), 0.172),
          at(offset(socket, dir, halfSock), 0.172),
          0.127,
          0.061,
          black,
        );
        lamp.bar(
          at(offset(socket, dir, -halfLamp), 0.155),
          at(offset(socket, dir, halfLamp), 0.155),
          0.033,
          0.064,
          0xffbc7c,
        );
        const halfFoot = Math.min(0.095, bayLength * 0.2);
        lamp.bar(
          at(offset(foot, dir, -halfFoot), -0.134),
          at(offset(foot, dir, halfFoot), -0.134),
          0.045,
          0.019,
          0xffcf95,
        );
      }
    }

    // Tiered cladding progression begins deliberately after the weld passes each bay.
    const bayStart = 0.53 + fraction * 0.155;
    const lowerLift = ease(p, bayStart, bayStart + 0.135);
    const upperLift = ease(p, bayStart + 0.085, Math.min(0.92, bayStart + 0.225));

    // Retractable orbital safety barrier rail protects open deck edges until
    // the bay's lower bulkhead wall panel rises into place.
    const safetyDeploy = ease(extension, 0.84, 1) * (1 - ease(lowerLift, 0.06, 0.42));
    if (safetyDeploy > 0.02 && line < 0.88 && bayLength > 0.35) {
      const railH = 0.25 + safetyDeploy * 0.68;
      const midRailH = 0.25 + safetyDeploy * 0.36;
      const [rA, rB] = span(railH, -0.055);
      const [mA, mB] = span(midRailH, -0.055);
      if (railH > line + 0.04) {
        pipe.bar(between(rA, rB, 0.06), between(rA, rB, 0.94), 0.028, 0.028, brass);
        if (bayLength > 0.65) {
          trim.bar(between(rA, rB, 0.34), between(rA, rB, 0.66), 0.048, 0.018, amber, 6);
        }
      }
      if (midRailH > line + 0.04) {
        pipe.bar(between(mA, mB, 0.06), between(mA, mB, 0.94), 0.02, 0.02, steel);
      }
      for (const sFrac of [0.1, 0.9]) {
        const postBase = offset(between(a, b, sFrac), outward, -0.055);
        const postBot = Math.max(line, 0.24);
        if (railH > postBot + 0.04) {
          pipe.bar(at(postBase, postBot), at(postBase, railH + 0.02), 0.026, 0.026, black);
          lamp.place(at(postBase, railH + 0.042), 0.032, 0.022, 0.032, amber);
        }
      }
    }

    if (top < 0.319 || top <= line) continue;
    const head = at(a, leftTop),
      tail = at(b, rightTop);
    // Upper structural header girder with top channel, soffit flange and bolted splice plates.
    solid.bar(head, tail, 0.122, 0.169, graphite);
    trim.bar(at(head, leftTop + 0.058), at(tail, rightTop + 0.058), 0.013, 0.075, black);
    solid.bar(at(head, leftTop - 0.086), at(tail, rightTop - 0.086), 0.048, 0.118, 0x635a52);
    trim.bar(
      at(offset(head, outward, 0.082), leftTop - 0.012),
      at(offset(tail, outward, 0.082), rightTop - 0.012),
      0.025,
      0.016,
      steel,
    );
    if (top > 1.2 && line < top - 0.18) {
      for (const f of [0.337, 0.663]) {
        const splice = between(head, tail, f);
        trim.place(splice, 0.128, 0.144, 0.126, 0x3f3b39);
        pin.place(at(splice, splice.y + 0.076), 0.035, 0.014, 0.035, steel);
        pin.place(at(splice, splice.y - 0.076), 0.03, 0.012, 0.03, brass);
      }
    }

    // Diagonal structural truss brace with bolted end clevises.
    if (line < top - 0.185) {
      const lo = 0.231,
        hi = (index % 2 ? rightTop : leftTop) - 0.085;
      const base = index % 2 ? a : b,
        peak = index % 2 ? b : a;
      const cut = clamp((line - lo) / (hi - lo));
      const lower = at(between(base, peak, cut), Math.max(lo, line));
      const upper = at(peak, hi);
      solid.bar(lower, upper, 0.099, 0.092, 0x625f5d);
      trim.bar(offset(lower, outward, 0.046), offset(upper, outward, 0.046), 0.049, 0.018, black);
      const braceDir = upper.clone().sub(lower);
      if (braceDir.lengthSq() > 0.0001) {
        braceDir.normalize();
        const half = braceDir.clone().multiplyScalar(0.055);
        for (const s of [0.133, 0.867]) {
          const slot = between(lower, upper, s);
          trim.bar(
            slot.clone().sub(half),
            slot.clone().add(half),
            0.137,
            0.121,
            ridge - hi < 0.25 ? 0x56483a : graphite,
          );
          pin.place(offset(slot, outward, 0.064), 0.026, 0.022, 0.026, steel);
        }
      }
    }

    // Stage 1: Lower structural bulkhead panel (0.246 .. 1.14 m) slides smoothly out of the sill,
    // followed by an interior service/equipment manifold rising inside the lower bay.
    const lowerTop = 0.246 + lowerLift * 0.894;
    const lowerBot = Math.max(line, 0.246);
    if (lowerLift > 0.001 && lowerTop > lowerBot + 0.01) {
      const [u, v] = span((lowerBot + lowerTop) / 2, 0.106);
      trim.bar(between(u, v, 0.036), between(u, v, 0.964), lowerTop - lowerBot, 0.082, 0x604635, 8);
      // Horizontal locking rail riding cleanly at the top edge of the lower panel.
      const [capA, capB] = span(lowerTop, 0.114);
      trim.bar(capA, capB, 0.046, 0.118, steel, 11);
      // Exterior bolted seam clamps along the mid-belt once seated.
      if (lowerLift > 0.72 && lowerTop > line + 0.06) {
        const [bA, bB] = span(lowerTop - 0.01, 0.156);
        trim.bar(between(bA, bB, 0.18), between(bA, bB, 0.34), 0.062, 0.024, brass, 11);
        trim.bar(between(bA, bB, 0.66), between(bA, bB, 0.82), 0.062, 0.024, brass, 11);
      }
      // Compact interior bulkhead equipment manifold rising right after safety rails retract.
      if (bayLength > 0.92 && lowerLift > 0.36) {
        const eqLift = ease(lowerLift, 0.36, 0.96);
        const eqTop = 0.26 + eqLift * 0.64;
        const eqBot = Math.max(line, 0.26);
        if (eqTop > eqBot + 0.04) {
          const [eA, eB] = span((eqBot + eqTop) / 2, 0.022);
          trim.bar(between(eA, eB, 0.26), between(eA, eB, 0.74), eqTop - eqBot, 0.092, 0x3b383a, 11);
          if (eqTop - eqBot > 0.18) {
            const [gA, gB] = span(eqTop - 0.09, -0.026);
            trim.bar(between(gA, gB, 0.32), between(gA, gB, 0.68), 0.075, 0.016, black, 11);
            const led = mixHex(0x273540, 0x87dcf1, ease(eqLift, 0.62, 1));
            lamp.bar(between(gA, gB, 0.44), between(gA, gB, 0.56), 0.018, 0.022, led, 12);
          }
        }
      }
    }

    // Stage 2: Upper pressure cladding panel (1.14 .. 2.28 m) rises rigidly from the mid-belt
    // up to the header girder, carrying fixed equipment louvers and integrated work lamps.
    const upperTop = 1.14 + upperLift * 1.14;
    const upperBot = Math.max(line, 1.14);
    if (upperLift > 0.001 && upperTop > upperBot + 0.01) {
      const [u, v] = span((upperBot + upperTop) / 2, 0.106);
      trim.bar(between(u, v, 0.036), between(u, v, 0.964), upperTop - upperBot, 0.082, 0x624837, 8);
      // Machined upper locking seal flange seating into the top girder.
      const [lipA, lipB] = span(upperTop, 0.116);
      trim.bar(lipA, lipB, 0.048, 0.122, steel, 11);

      // Recessed exterior service louver housing riding rigidly on the upper panel.
      const louverY = upperTop - 0.68;
      if (louverY > Math.max(line + 0.09, 1.24) && bayLength > 0.75) {
        const [lA, lB] = span(louverY, 0.152);
        trim.bar(between(lA, lB, 0.24), between(lA, lB, 0.76), 0.16, 0.022, black, 11);
        for (const dy of [-0.042, 0, 0.042]) {
          const [sA, sB] = span(louverY + dy, 0.164);
          trim.bar(between(sA, sB, 0.28), between(sA, sB, 0.72), 0.018, 0.014, steel, 11);
        }
      }

      // Integrated work-lamp valance mounted near the top of the upper panel.
      // Powers up smoothly as the upper panel seats into the top busbar.
      const lampY = upperTop - 0.175;
      if (lampY > Math.max(line + 0.06, 1.26)) {
        const [hA, hB] = span(lampY, 0.15);
        trim.bar(between(hA, hB, 0.13), between(hA, hB, 0.87), 0.112, 0.022, black, 11);
        const [iA, iB] = span(lampY, 0.056);
        trim.bar(between(iA, iB, 0.16), between(iA, iB, 0.84), 0.092, 0.024, black, 11);
        const power = ease(upperLift, 0.66, 0.98);
        const extColor = mixHex(0x3b3532, 0xf9ae6b, power);
        const intColor = mixHex(0x3b3532, 0xffd694, power);
        lamp.bar(between(hA, hB, 0.24), between(hA, hB, 0.76), 0.034, 0.028, extColor, 12);
        lamp.bar(between(iA, iB, 0.25), between(iA, iB, 0.75), 0.028, 0.04, intColor, 12);
      }
    }
  }

  // A temporary lintel connects the jambs over each opening so the torch
  // passes over every hatch cleanly without closing the 1.25 x 1.85 m doorway.
  for (const port of doors) {
    const h = height(clamp((join.dot(normal) - port.join.dot(normal)) / depth));
    if (h < 2.263 || line > h) continue;
    const tangent = new V(-port.normal.z, 0, port.normal.x);
    const reach = 0.751 * ease(h, 2.263, ridge);
    for (const sign of [-1, 1]) {
      const edge = at(offset(port.join, tangent, sign * 0.751), h);
      const end = offset(edge, tangent, -sign * reach);
      solid.bar(edge, end, 0.139, 0.178, graphite);
      trim.bar(at(edge, h - 0.086), at(end, h - 0.086), 0.047, 0.108, steel);
      // Bolted jamb-to-lintel gusset corner.
      pin.place(at(offset(port.join, tangent, sign * 0.68), h + 0.075), 0.032, 0.016, 0.032, brass);
    }
    if (h > 2.367 && line < h - 0.152) {
      const header = at(port.join, h - 0.13);
      trim.bar(offset(header, tangent, -0.44), offset(header, tangent, 0.44), 0.084, 0.164, black);
      const stripe = offset(header, port.normal, -0.088);
      lamp.bar(offset(stripe, tangent, -0.265), offset(stripe, tangent, 0.265), 0.027, 0.031, 0xffc58f);
    }
  }

  // An uninterrupted welded cap passes over the hatch without closing the opening.
  for (const { a, b, span, start } of rim.spans) {
    const end = clamp((front * rim.length - start) / span);
    if (!end) continue;
    const u = at(a, ridge + 0.065),
      v = at(b, ridge + 0.065);
    solid.bar(u, between(u, v, end), 0.038, 0.045, 0x987651);
    const hot = clamp((front * rim.length - 0.221 - start) / span);
    if (p < 0.807) lamp.bar(between(u, v, hot), between(u, v, end), 0.041, 0.049, amber);
  }
}

export function erect(draw: Palette, layout: Layout, p: number) {
  for (const door of layout.doors) airlock(draw, door, p);
  deck(draw, layout, p);
  walls(draw, layout, p);
}
