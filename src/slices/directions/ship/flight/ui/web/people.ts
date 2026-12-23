import * as T from "three";
import { point, group, type Parts, type Survey } from "./parts";

// Joint coordinates are measured in the same assembly pose as the deck.
// Motion is local to the skeleton, without translating the contact points.
export function people(ship: T.Group, t: Parts) {
  const mira = group(ship),
    lev = group(ship);
  function limb(parent: T.Group, pos: Survey) {
    const pivot = point(pos),
      node = group(parent, pivot);
    return {
      node,
      segment: (a: Survey, b: Survey, r: number, e = r) =>
        t.tube(node, "crew", a, b, r, e, pivot),
      oval: (a: Survey, x: number, y: number, z: number) =>
        t.oval(node, "crew", a, x, y, z, pivot),
    };
  }
  const seat = limb(mira, [1228, 356, 97]);
  seat.oval([1224, 345, 102], 32, 21, 31);
  seat.segment([1215, 350, 98], [1210, 299, 152], 25, 29);
  seat.oval([1210, 304, 150], 28, 20, 25);
  seat.segment([1211, 293, 162], [1214, 280, 176], 10);
  const head = limb(mira, [1215, 292, 165]);
  head.oval([1216, 274, 184], 16.7, 20, 16.9);
  head.oval([1202, 270, 190], 10, 10, 10);
  head.oval([1229, 277, 183], 4, 6, 5);
  const hands = limb(mira, [1219, 315, 139]);
  hands.segment([1217, 304, 148], [1231, 338, 117], 13, 11);
  hands.segment([1230, 336, 118], [1280, 332, 126], 10, 6);
  hands.oval([1285, 331, 127], 9, 5, 7);
  hands.segment([1221, 310, 149], [1254, 317, 123], 9, 7);
  hands.oval([1262, 318, 125], 10, 6, 8);
  seat.segment([1220, 348, 96], [1264, 360, 89], 15, 14);
  seat.segment([1260, 361, 89], [1258, 404, 44], 12, 9);
  seat.oval([1266, 408, 42], 15, 8, 9);
  // Jacket, padded trousers, boots, tool hand and two articulating arms.
  const mechanic = limb(lev, [613, 548, 67]);
  mechanic.segment([605, 550, 65], [645, 486, 121], 28, 30);
  mechanic.oval([643, 495, 114], 30, 29, 26);
  mechanic.oval([610, 546, 68], 31, 30, 26);
  mechanic.segment([640, 493, 131], [674, 477, 145], 15);
  const lhead = limb(lev, [663, 485, 132]);
  lhead.oval([677, 474, 143], 22, 23, 22);
  lhead.oval([683, 486, 132], 12, 12, 13);
  const arm = limb(lev, [635, 499, 127]);
  arm.segment([634, 499, 126], [653, 551, 78], 18, 14);
  arm.segment([654, 549, 78], [682, 583, 51], 12, 10);
  arm.oval([689, 588, 49], 15, 11, 13);
  for (const s of [0, 1]) {
    const leg = limb(lev, [601, 563, 51]);
    leg.segment(
      [604 + s * 8, 559 - s * 8, 55],
      [644 + s * 19, 594 - s * 12, 24],
      19,
      17,
    );
    leg.oval([650 + s * 11, 594 - s * 11, 24], 18, 15, 19);
    leg.segment(
      [649 + s * 13, 602 - s * 10, 19],
      [589 + s * 5, 596 - s * 14, 21],
      14,
      12,
    );
    leg.oval([582 + s * 8, 597 - s * 16, 25], 15, 21, 12);
  }
  const weld = point([712, 576, 31]);
  const flash = t.glow(ship, weld, 0xaee0ff, 116, 0.35);
  const arc = new T.PointLight(0x52baff, 900, 248);
  arc.position.copy(weld);
  ship.add(arc);
  const sparks = new T.BufferGeometry();
  const points = new Float32Array(3 * 19);
  sparks.setAttribute("position", new T.BufferAttribute(points, 3));
  const sparkMat = new T.PointsMaterial({
    color: 0xffbc73,
    size: 2.3,
    blending: T.AdditiveBlending,
    transparent: true,
    depthWrite: false,
  });
  const particles = new T.Points(sparks, sparkMat);
  ship.add(particles);
  particles.frustumCulled = false;
  return {
    mira,
    anchor: head.node,
    advance(time: number, talk: boolean) {
      const work = Math.max(0, Math.sin(time * 1.65));
      mechanic.node.rotation.z = -0.022 * work;
      lhead.node.rotation.x = 0.061 * Math.cos(time * 1.91);
      head.node.rotation.y +=
        ((talk ? 0.094 : 0) +
          0.038 * Math.sin(time * 1.6) -
          head.node.rotation.y) *
        0.1;
      head.node.rotation.x = 0.025 * Math.sin(time * 2.1);
      hands.node.rotation.z = 0.018 * Math.sin(time * 2.7);
      arm.node.rotation.z = 0.052 * Math.sin(time * 1.65);
      arc.intensity = work ** 6 * (850 + Math.sin(time * 31) * 440);
      sparkMat.opacity = work ** 3;
      flash.material.opacity = arc.intensity / 1450;
      for (let i = 0; i < 19; i++) {
        const a = (time * 2.13 + i * 0.319) % 1;
        points[3 * i] = weld.x + a * Math.sin(i * 36) * 78;
        points[3 * i + 1] = weld.y + (110 + Math.cos(i) * 72) * a - 187 * a * a;
        points[3 * i + 2] = weld.z + Math.cos(i * 2.64) * a * 73;
      }
      sparks.getAttribute("position").needsUpdate = true;
    },
  };
}
