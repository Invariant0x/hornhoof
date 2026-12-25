import type { WeightShift } from "./gait";
import type { Template } from "./anatomy";
import { skinSuit, type SuitData } from "./rig";
import { languageFor } from "#locale";
import { face } from "./face";
import { uniform } from "./fabric";
import { insignia } from "./insignia";
import { handling } from "./handling";
import { appearance, type Appearance, type Cast, type Profile } from "./appearance";
export type { Cast, Profile } from "./appearance";
import { beds as berths } from "./posture";
import type { Seat, SeatLocation } from "./seats";
import * as T from "three";
import type { WorldSnapshot } from "../../../routines/contract/world";
import { Items, type Held } from "./items";
import { Director } from "./director";
import { roomName, personName } from "./labels";
import type { FigureState } from "./figure";
import { start, step, duration, type Leg, type Motion } from "./motion";
import type { Layout } from "./routes";
import { group, texture, type V } from "#graphics";
import { slateDisplay, animate, isCup } from "./crew-animate";
import { bedding } from "./crew-scenes";
const sides = [-1, 1] as const;
const { sin, cos, PI } = Math;
const vec = (x = 0, y = 0, z = 0) => new T.Vector3(x, y, z);
const clamp = T.MathUtils.clamp;
const smooth = T.MathUtils.smoothstep;

// Indexed cross-sections in local joint space. Rigid accessories share the
// same vertex-coloured skin as the figure, including sleeves, hair and boots.
type Ring = [
  y: number,
  depth: number,
  width: number,
  x?: number,
  z?: number,
  tone?: number,
  wrinkle?: number,
];
export class Figure {
  private surfaces: number[] = [];
  private tag = 0;
  constructor(readonly look: Appearance) {}
  material(tag: number) {
    this.tag = tag;
  }
  bones: T.Bone[] = [];
  private joint = 0;
  private weights: number[] = [];
  private woven = false;
  private pos: number[] = [];
  private colors: number[] = [];
  private indices: number[] = [];
  private joints: number[] = [];
  private uv: number[] = [];
  private currentColor = new T.Color();
  private readonly backs: number[] = [];
  private suitStart = 0;
  private suitEnd = 0;

  bone(name: string) {
    const b = new T.Bone();
    b.name = name;
    this.bones.push(b);
    this.resume(b);
    return b;
  }

  resume(bone: T.Bone) {
    this.joint = this.bones.indexOf(bone);
    this.tag = 0;
    this.woven = !/^(hand|head|eyelids|prop|ankle)/.test(bone.name);
  }

  private vertex(x: number, y: number, z: number, tone: number, u: number, v: number) {
    this.pos.push(x, y, z);
    this.surfaces.push(this.tag);
    const { r, g, b } = this.currentColor;
    this.colors.push(tone * r, tone * g, tone * b);
    this.joints.push(this.joint, 0, 0, 0);
    this.weights.push(255, 0, 0, 0);
    if (this.tag === 1) {
      const flags =
        (this.look.freckles ? 1 : 0) +
        (this.look.gray ? 2 : 0) +
        (this.look.beard ? 4 : 0) +
        (this.look.fullBeard ? 8 : 0);
      this.uv.push(this.look.portrait, flags + (this.look.fine ? 16 : 0) + 0.125);
    } else if (this.tag === 2) {
      this.uv.push(0.5 + (Math.abs(z) - 0.0328 * this.look.headWidth) / 0.01265, 0.5 - y / 0.01265);
    } else if (this.tag >= 8) {
      this.uv.push(u, v);
    } else if (this.tag === 3) this.uv.push(u, v);
    else this.uv.push(this.woven ? u : 0, this.woven ? v : 0);
  }

  suit(data: SuitData, colors: (x: number, y: number, z: number) => [number, number, number]) {
    const first = this.pos.length / 3,
      offset = this.bones.length;
    this.suitStart = first;
    this.suitEnd = first + data.p.length / 3;
    // UV.x packs the body in bit zero and the number of flat utility
    // pockets above it. UV.y remains available for clothing and insignia.
    const pockets = this.look.pouchMode === "none" ? 0 : this.look.pouchMode === "single" ? 1 : 2;
    const cut = Number(this.look.fine) + 2 * pockets;
    const joints = data.names.map((name) => this.bone("uniform/" + name));
    for (let i = 0; i < data.p.length; i += 3) {
      const x = data.p[i]! / 31000,
        y = data.p[i + 1]! / 31000,
        z = data.p[i + 2]! / 31000;
      const [hex, tag, tone] = colors(x, y, z);
      const c = this.currentColor.setHex(hex);
      this.pos.push(x, y, z);
      this.surfaces.push(tag);
      this.colors.push(c.r * tone, c.g * tone, c.b * tone);
      this.uv.push(cut, (this.look.tier - 1) * 16 + this.look.set * 4 + (this.look.seed % 4));
    }
    for (let j = 0; j < data.j.length; j++) {
      this.joints.push(offset + data.j[j]!);
      this.weights.push(data.w[j]!);
    }
    for (const index of data.t) this.indices.push(first + index);
    return joints;
  }

  template(
    data: Template,
    shape: (
      x: number,
      y: number,
      z: number,
      tag: number,
      index: number,
    ) => [number, number, number, number | T.Color, number, number],
    neck: T.Bone,
  ) {
    const first = this.pos.length / 3;
    for (let i = 0; i < data.sets.length; i++) {
      const [x, y, z, color, tone, neckWeight] = shape(
        data.p[i * 3]! / 120000,
        data.p[i * 3 + 1]! / 120000,
        data.p[i * 3 + 2]! / 120000,
        data.sets[i]!,
        i,
      );
      this.currentColor.set(color);
      this.vertex(x, y, z, tone * (0.195 + (0.805 * data.ao[i]!) / 255), x * 3, y * 3);
      const weight = Math.round(neckWeight * 255);
      this.weights[this.weights.length - 4] = 255 - weight;
      this.weights[this.weights.length - 3] = weight;
      this.joints[this.joints.length - 3] = this.bones.indexOf(neck);
    }
    for (let i = 0; i < data.triangles.length; i += 3) {
      this.indices.push(
        first + data.triangles[i]!,
        first + data.triangles[i + 1]!,
        first + data.triangles[i + 2]!,
      );
    }
  }

  // A cutout hairstyle shares the head's skeleton. Weight long tips toward
  // the neck so a glance does not swing the entire length through a shoulder.
  card(
    words: Int16Array,
    index: number,
    tint: number,
    neck: T.Bone,
    fit: (x: number, y: number, z: number) => [number, number, number, number],
  ) {
    const first = this.pos.length / 3,
      count = words[0]!,
      offset = 2 + count * 5;
    const slot = this.bones.indexOf(neck);
    this.currentColor.setHex(tint);
    for (let i = 2; i < offset; i += 5) {
      const [x, y, z, weight] = fit(words[i]! / 48000, words[i + 1]! / 48000, words[i + 2]! / 48000);
      const u = ((index % 3) + 0.004 + (0.992 * words[i + 3]!) / 32000) / 3;
      const v = (Math.floor(index / 3) + 0.004 + (0.992 * words[i + 4]!) / 32000) / 3;
      this.vertex(x, y, z, 1, u, v);
      if (weight > 0) {
        const w = Math.round(weight * 255);
        this.weights[this.weights.length - 4] = 255 - w;
        this.weights[this.weights.length - 3] = w;
        this.joints[this.joints.length - 3] = slot;
      }
    }
    for (let i = offset; i < words.length; i += 3) {
      const a = first + words[i]!,
        b = first + words[i + 1]!,
        k = first + words[i + 2]!;
      this.indices.push(a, b, k);
      this.backs.push(k, b, a);
    }
  }

  // A smooth parametric patch in the current bone's frame. Shared
  // vertices carry both the contour normals and local pigment.
  patch(
    columns: number,
    rows: number,
    point: (u: number, v: number) => [number, number, number, number, number],
    wrap = false,
    reverse = false,
    drape?: { bone: T.Bone; weight: (t: number) => number },
  ) {
    const first = this.pos.length / 3;
    const width = wrap ? columns : columns + 1;
    for (let j = 0; j <= rows; j++)
      for (let i = 0; i < width; i++) {
        const [x, y, z, color, tone] = point(i / columns, j / rows);
        this.currentColor.setHex(color);
        this.vertex(x, y, z, tone, i / columns, j / rows);
        if (drape) {
          const w = Math.round(255 * drape.weight(j / rows));
          this.weights[this.weights.length - 4] = 255 - w;
          this.weights[this.weights.length - 3] = w;
          this.joints[this.joints.length - 3] = this.bones.indexOf(drape.bone);
        }
      }
    for (let j = 0; j < rows; j++)
      for (let i = 0; i < columns; i++) {
        const a = first + j * width + i,
          b = first + j * width + ((i + 1) % width);
        if (reverse) this.indices.push(a, b, a + width, b, b + width, a + width);
        else this.indices.push(a, a + width, b, b, a + width, b + width);
      }
  }

  private connect(first: number, rings: number, n: number, open = false) {
    const last = first + n * (rings - 1);
    for (let row = first; row < last; row += n)
      for (let i = 0; i < n; i++) {
        const a = row + i,
          b = row + ((i + 1) % n);
        this.indices.push(a, a + n, b, b, a + n, b + n);
      }
    if (open) return;
    for (let k = 1; k < n - 1; k++)
      this.indices.push(first, first + k, first + k + 1, last, last + k + 1, last + k);
  }

  loft(color: number, rings: Ring[], n = 12, open = false) {
    if (n === 12) n = 20;
    const first = this.pos.length / 3;
    this.currentColor.set(color);
    for (const [y, rx, rz, x = 0, z = 0, tone = 1, fold = 0] of rings) {
      for (let i = 0; i < n; i++) {
        const a = (i * 2 * PI) / n;
        const r = 1 + fold * (0.32 * cos(5 * a + 20 * y) + 0.29 * sin(3 * a + 12 * y));
        const xx = x + rx * r * cos(a),
          zz = z + rz * r * sin(a);
        this.vertex(
          xx,
          y + fold * 0.115 * sin(2 * a + y * 9),
          zz,
          tone * (0.97 + 0.03 * cos(a * 2) + fold * cos(4 * a + 20 * y)),
          (zz + xx) * 3,
          y * 3,
        );
      }
    }
    this.connect(first, rings.length, n, open);
  }

  oval(c: number, x: number, y: number, z: number, rx: number, ry: number, rz: number, n = 8) {
    const rings: Ring[] = [];
    const rows = n > 13 ? 9 : n > 9 ? 7 : 5;
    for (let i = 0; i <= rows; i++) {
      const a = (i / rows - 0.5) * 3.04;
      rings.push([y + ry * sin(a), rx * cos(a), rz * cos(a), x, z, 0.94 + 0.06 * sin(a)]);
    }
    this.loft(c, rings, n);
  }

  cord(c: number, thickness: number, points: V[], n = 5, flat = 1) {
    const first = this.pos.length / 3;
    this.currentColor.set(c);
    const tangent = vec(),
      normal = vec(),
      binormal = vec(),
      p = vec(),
      end = vec();
    for (let i = 0; i < points.length; i++) {
      p.fromArray(points[i]!);
      tangent
        .fromArray(points[Math.min(i + 1, points.length - 1)]!)
        .sub(end.fromArray(points[Math.max(0, i - 1)]!))
        .normalize();
      if (!i) normal.set(0, 0, 1);
      if (Math.abs(normal.dot(tangent)) > 0.98) {
        if (Math.abs(tangent.x) > 0.8) normal.set(0, 1, 0);
        else normal.set(1, 0, 0);
      }
      normal.addScaledVector(tangent, -normal.dot(tangent)).normalize();
      binormal.crossVectors(normal, tangent);
      for (let j = 0; j < n; j++) {
        const a = (j * 2 * PI) / n;
        end
          .copy(p)
          .addScaledVector(normal, thickness * cos(a))
          .addScaledVector(binormal, thickness * flat * sin(a));
        this.vertex(end.x, end.y, end.z, 1, j / n, i * 0.2);
      }
    }
    this.connect(first, points.length, n);
  }

  finish(base: T.Group, fabric: T.Material) {
    const geometry = new T.BufferGeometry();
    geometry.setAttribute("position", new T.Float32BufferAttribute(this.pos, 3));
    geometry.setAttribute("uv", new T.Float32BufferAttribute(this.uv, 2));
    geometry.setAttribute("color", new T.Float32BufferAttribute(this.colors, 3));
    geometry.setAttribute("surface", new T.Uint8BufferAttribute(this.surfaces, 1));
    geometry.setAttribute("skinIndex", new T.Uint8BufferAttribute(this.joints, 4));
    geometry.setAttribute("skinWeight", new T.Uint8BufferAttribute(this.weights, 4, true));
    geometry.setIndex(this.indices);
    geometry.computeVertexNormals();
    // Add the reverse windings after computing normals. Otherwise the two
    // faces of a ribbon cancel and it loses the key light on both sides.
    if (this.backs.length) geometry.setIndex(this.indices.concat(this.backs));
    const mesh = new T.SkinnedMesh(geometry, fabric);
    mesh.name = base.name + " · uniform";
    mesh.add(...this.bones);
    const skeleton = new T.Skeleton(this.bones);
    mesh.bind(skeleton);
    mesh.boundingSphere = new T.Sphere(vec(0, 0.94, 0), 1.52);
    geometry.addEventListener("dispose", () => skeleton.dispose());
    base.add(mesh);

    // The low six bits are the uniform style. The high bits select the
    // provider tile. Only change this buffer when the binding changes.
    const start = this.suitStart, end = this.suitEnd;
    const uv = geometry.getAttribute("uv") as T.BufferAttribute;
    const style = uv.getY(start);
    let slot = 0;
    return (next: number) => {
      if (slot === next) return;
      slot = next;
      for (let i = start; i < end; i++) uv.setY(i, style + next * 64);
      uv.addUpdateRange(start * 2, (end - start) * 2);
      uv.needsUpdate = true;
    };
  }
}

// Distances use the figure's own frame. All segments keep local +Z across
// the body, so bent limbs don't roll when a hand crosses the centreline.
function solver() {
  const along = vec(),
    up = vec(),
    front = vec(),
    across = vec(),
    pole = vec(),
    joint = vec();
  const axes = new T.Matrix4();
  function segment(bone: T.Bone, base: T.Vector3, end: T.Vector3, len: number) {
    up.subVectors(base, end);
    bone.scale.y = up.length() / len;
    up.normalize();
    front.set(up.y, -up.x, 0).normalize();
    across.crossVectors(front, up);
    bone.quaternion.setFromRotationMatrix(axes.makeBasis(front, up, across));
    bone.position.copy(base);
  }
  return function articulate(
    a: T.Bone,
    b: T.Bone,
    start: T.Vector3,
    end: T.Vector3,
    upper: number,
    lower: number,
    s: number,
    leg = false,
    kneel = false,
  ) {
    if (kneel) {
      joint.set(0.311, 0.1, s * 0.133);
    } else {
      along.subVectors(end, start);
      const d = Math.max(0.01, along.length());
      along.normalize();
      if (leg) pole.set(1, 0.06, s * 0.036);
      else pole.set(-0.66, -1, s * 0.258);
      pole.addScaledVector(along, -pole.dot(along)).normalize();
      const reach = Math.min(d, upper + lower - 0.002);
      const offset = (upper * upper - lower * lower + reach * reach) / (2 * reach);
      const elbow = Math.sqrt(Math.max(0, upper * upper - offset * offset));
      joint
        .copy(start)
        .addScaledVector(along, (offset * d) / reach)
        .addScaledVector(pole, elbow);
    }
    segment(a, start, joint, upper);
    segment(b, joint, end, lower);
  };
}

function props(f: Figure) {
  const brew = f.bone("drink");
  f.material(12);
  f.loft(
    0x64351c,
    [
      [-0.003, 0.055, 0.055],
      [0, 0.057, 0.057],
      [0.001, 0.053, 0.053],
    ],
    28,
  );
  const tea = f.bone("cup");
  f.material(12);
  {
    f.loft(
      0xe5d6bf,
      [
        [-0.064, 0.05, 0.05],
        [-0.059, 0.056, 0.056],
        [-0.051, 0.059, 0.059],
        [0.041, 0.065, 0.065],
        [0.059, 0.066, 0.066],
        [0.063, 0.065, 0.065],
        [0.065, 0.061, 0.061],
        [0.063, 0.059, 0.059],
        [0.013, 0.057, 0.057],
      ],
      32,
    );
    f.loft(
      0x214150,
      [
        [0.055, 0.0668, 0.0668],
        [0.06, 0.0669, 0.0669],
        [0.063, 0.0654, 0.0654],
      ],
      32,
      true,
    );
    f.loft(
      0xb68851,
      [
        [0.049, 0.0664, 0.0664],
        [0.052, 0.0664, 0.0664],
      ],
      32,
      true,
    );
    f.cord(
      0xcdad8b,
      0.01,
      [
        [0.018, 0.033, 0.059],
        [0.015, 0.032, 0.097],
        [0.012, 0.008, 0.11],
        [0.01, -0.022, 0.101],
        [0.009, -0.031, 0.052],
      ],
      7,
    );
  }
  return { tea, brew };
}

function member(
  parent: T.Group,
  material: T.Material,
  shadow: T.Material,
  id: string,
  profile?: Profile,
) {
  const base = group(parent, 0, 0, 0);
  const look = appearance(id, profile);
  const scale =
    (look.fine ? 0.974 : 1.019) * look.height;
  base.scale.setScalar(scale);
  const f = new Figure(look);
  const body = f.bone("spine"),
    hips = f.bone("pelvis"),
    width = look.fine ? 0.151 : 0.171;
  const { head, lids, neck, pupil } = face(f);
  const limbs = sides.map((s) => ({
    s,
    upper: f.bone("shoulder" + s),
    fore: f.bone("elbow" + s),
    hand: f.bone("hand" + s),
    thigh: f.bone("hip" + s),
    shin: f.bone("knee" + s),
    foot: f.bone("ankle" + s),
  }));
  const dress = skinSuit(f, body, hips, limbs, scale);
  const { tea, brew } = props(f);
  const setMark = f.finish(base, material);
  // One soft contact shadow plus two smaller prints which rotate with
  // the shoes, losing definition as each sole rolls away from the deck.
  const contact = new T.InstancedMesh(new T.PlaneGeometry(1, 1).rotateX(-PI / 2), shadow, 3);
  contact.instanceMatrix.setUsage(T.DynamicDrawUsage);
  contact.frustumCulled = false;
  const matrix = new T.Matrix4(),
    size = vec();
  contact.setMatrixAt(0, matrix.makeScale(0.92, 1, 0.68).setPosition(0.047, 0.009, 0));
  base.add(contact);
  function ground() {
    pupil.scale.y = lids.scale.y;
    if (!contact.visible) return;
    for (let i = 0; i < limbs.length; i++) {
      const foot = limbs[i]!.foot;
      const az = foot.rotation.y;
      const proximity = 1 - smooth(foot.position.y, 0.103, 0.228);
      matrix.makeRotationY(az).scale(size.set(0.438 * proximity, 1, 0.223 * proximity));
      matrix.setPosition(foot.position.x + 0.056 * cos(az), 0.012, foot.position.z - 0.056 * sin(az));
      contact.setMatrixAt(1 + i, matrix);
    }
    contact.instanceMatrix.needsUpdate = true;
  }
  const ik = solver();
  let hipHeight = 0.926;
  hips.position.y = hipHeight;
  const start = vec(),
    target = vec();
  function pose(
    t: number,
    lean: number,
    nod: number,
    yaw: number,
    twist = 0,
    lift = 0,
    rock = 0,
    setback = 0,
    step?: WeightShift,
  ) {
    const roll = step?.roll ?? 0;
    hips.position.set((step?.lead ?? 0) - setback, hipHeight + lift, rock);
    hips.rotation.set(roll, (step?.yaw ?? 0) + clamp(-0.44 * twist, -0.077, 0.077), 0, "YXZ");
    // The ribcage rises gently even with hands resting on a fixed prop.
    const breath = sin(t * 1.48 + (look.seed % 7)) * 0.006;
    body.scale.set(1 + breath * 0.52, look.torso * (1 + breath), 1 + breath * 0.72);
    body.position.copy(hips.position);
    body.rotation.set(-0.32 * roll, twist, -lean, "YZX");
    head.position
      .set(0.032, 0.696 * look.torso + 0.56 * breath, 0)
      .applyQuaternion(body.quaternion)
      .add(body.position);
    head.rotation.set(0.03 * twist - 0.12 * roll, yaw, -nod, "YZX");
    neck.position.copy(head.position);
    neck.quaternion.copy(body.quaternion);
    lids.position.copy(head.position);
    lids.quaternion.copy(head.quaternion);
    // Tiny changes of fixation share the simulation clock, including pause.
    const glance = sin(t * 0.838 + (look.seed % 17)) + 0.475 * sin(1.877 * t);
    const aim = 0.00128 * Math.tanh(glance * 4);
    pupil.quaternion.copy(head.quaternion);
    pupil.position
      .set(-0.00004, 0.00035 * cos(t * 0.814), aim)
      .applyQuaternion(head.quaternion)
      .add(head.position);
    const phase = t * (1.03 + 0.074 * sin(look.seed % 11)) + 0.18 * sin(t * 0.67) + (look.seed % 13);
    const blink = Math.abs((phase % 4.37) - 2.18);
    lids.scale.y = 0.1 + 0.9 * smooth(blink, 0.013, 0.107);
  }
  function plant(s: number, x: number, y: number, z: number, pitch = 0, turn = 0, kneel = false) {
    const { thigh, shin, foot } = limbs[s < 0 ? 0 : 1]!;
    foot.position.set(x, y, z);
    foot.rotation.set(0, turn - 0.065 * s, pitch, "YZX");
    start
      .set(0, 0, 0.096 * s)
      .applyQuaternion(hips.quaternion)
      .add(hips.position);
    ik(thigh, shin, start, foot.position, 0.42, 0.412, s, true, kneel);
  }
  // Targets are the palm centres. Derive a wrist from each grip orientation
  // before solving the upper arm and forearm to keep tools in contact.
  function grip(s: number, x: number, y: number, z: number, pitch = 0, turn = 0, roll = 0) {
    const { upper, fore, hand } = limbs[s < 0 ? 0 : 1]!;
    hand.rotation.set(roll, turn, pitch, "YZX");
    target.set(x, y, z);
    hand.position.set(-0.09, 0.016, 0).applyQuaternion(hand.quaternion).add(target);
    start
      .set(0, (look.fine ? 0.462 : 0.464) * body.scale.y, width * s)
      .applyQuaternion(body.quaternion)
      .add(body.position);
    ik(upper, fore, start, hand.position, 0.311, 0.272, s);
  }
  const saved = f.bones.map(() => ({ pos: vec(), rotation: new T.Quaternion(), scale: vec() }));
  function remember() {
    f.bones.forEach((b, i) => {
      const frame = saved[i]!;
      frame.pos.copy(b.position);
      frame.rotation.copy(b.quaternion);
      frame.scale.copy(b.scale);
    });
  }
  function soften(amount: number, planting = false) {
    f.bones.forEach((b, i) => {
      if (b === tea || b === brew) return;
      if (planting && (b === limbs[0]!.foot || b === limbs[1]!.foot)) return;
      const frame = saved[i]!;
      b.position.lerp(frame.pos, 1 - amount);
      b.quaternion.slerp(frame.rotation, 1 - amount);
      b.scale.lerp(frame.scale, 1 - amount);
    });
    // Interpolate end effectors first, then solve a connected chain.
    // Blending independent skinned segments leaves gaps at knees and elbows.
    for (const side of sides) {
      const { upper, fore, hand, thigh, shin, foot } = limbs[side < 0 ? 0 : 1]!;
      start
        .set(0, (look.fine ? 0.462 : 0.464) * body.scale.y, width * side)
        .applyQuaternion(body.quaternion)
        .add(body.position);
      ik(upper, fore, start, hand.position, 0.311, 0.272, side);
      if (planting) continue;
      start
        .set(0, 0, 0.096 * side)
        .applyQuaternion(hips.quaternion)
        .add(hips.position);
      ik(thigh, shin, start, foot.position, 0.42, 0.412, side, true);
    }
  }
  // A low chair may be approached sideways from either armrest. Once
  // the feet are fixed in the deck frame, fit the pelvis to both legs.
  // This avoids lengthening the planted shin as the body pivots.
  function balance() {
    let drop = 0;
    for (const { s, foot } of limbs) {
      start
        .set(0, 0, 0.096 * s)
        .applyQuaternion(hips.quaternion)
        .add(hips.position);
      const horizontal = (start.x - foot.position.x) ** 2 + (start.z - foot.position.z) ** 2;
      const vertical = Math.sqrt(Math.max(0.01, 0.829 ** 2 - horizontal));
      drop = Math.max(drop, start.y - foot.position.y - vertical);
    }
    if (!drop) return;
    for (const b of [hips, body, head, neck, lids, pupil, tea, brew])
      b.position.y -= drop;
    for (const { s, upper, fore, hand, thigh, shin, foot } of limbs) {
      upper.position.y -= drop;
      fore.position.y -= drop;
      hand.position.y -= drop;
      start
        .set(0, 0, 0.096 * s)
        .applyQuaternion(hips.quaternion)
        .add(hips.position);
      ik(thigh, shin, start, foot.position, 0.42, 0.412, s, true);
    }
  }
  return {
    base,
    head,
    lids,
    tea,
    brew,
    pose,
    plant,
    grip,
    scale,
    look,
    contact,
    ground,
    dress,
    setMark,
    hips,
    hands: limbs.map((l) => l.hand),
    balance,
    feet: limbs.map((l) => l.foot),
    remember,
    soften,
    stance(h: number) {
      hipHeight = h;
    },
  };
}

export type Actor = ReturnType<typeof member>;
const PLACE = 0.35;
/** One row of the crew list: who, where, and what they are doing. */
export type Sailor = Readonly<{ id: string; name: string; room: string; action: string; working: boolean; level?: number }>;
/** Today's figures: one skinned body per person, posed from a `FigureState`. */
export function people(parent: T.Group) {
  const display = slateDisplay();
  const marks = insignia();
  const cloth = uniform(marks.map),
    bedclothes = bedding(parent);
  cloth.addEventListener("dispose", marks.dispose);
  const shade = texture(64, 64, (c) => {
    const grad = c.createRadialGradient(32, 32, 0, 32, 32, 32);
    grad.addColorStop(0, "#090508c0");
    grad.addColorStop(0.44, "#09050877");
    grad.addColorStop(1, "#09050800");
    c.fillStyle = grad;
    c.fillRect(0, 0, 64, 64);
  });
  const shadow = new T.MeshBasicMaterial({ map: shade, transparent: true, depthWrite: false });
  function build(id: string, profile: Profile | undefined, key: string, faceKey: string) {
    const actor = member(parent, cloth, shadow, id, profile);
    actor.base.name = id;
    const animatePose = animate(actor, display);
    const carry = handling(actor, animatePose.slate);
    // A real item replaces the built-in cup. Its pose is taken from that
    // bone (or from the palm) after the whole body has been solved.
    const mount = vec(),
      spin = new T.Quaternion(),
      unit = vec(1, 1, 1);
    let source: Held["mode"] | undefined;
    const motion: Motion = { x: 0, z: 0, floor: 0, yaw: 0, stride: 0, walk: 0, settled: 1, room: 0, working: false };
    let walked: FigureState["walk"],
      leg: Leg | undefined,
      chore: Motion["chore"];
    // The gait of a walk: the same way and the same moment give the same feet.
    function walking(state: FigureState) {
      const walk = state.walk!;
      if (walk !== walked) {
        walked = walk;
        leg = start(walk.path, walk.seconds, state.facing);
      }
      step(leg!, motion, Math.min(walk.elapsed, duration(leg!)));
    }
    function update(state: FigureState, clock: number, seat: Seat | undefined, bed: Motion["bed"]) {
      const still = !state.walk;
      motion.room = state.room;
      motion.settled = state.settled;
      motion.working = state.working;
      motion.carry = state.holding?.kind;
      motion.seat = seat;
      motion.bed = bed;
      if (state.reaching === undefined) chore = undefined;
      else if (chore?.top !== state.reaching) chore = { top: state.reaching, open: state.reaching < 0.6 };
      motion.chore = chore;
      if (still) {
        // Seats and berths are solved in the compartment as drawn, then turned with it.
        const { frame, position } = state;
        const own = seat || bed ? frame.local(position.x, position.z) : position;
        const on = seat?.approach ?? (bed && state.support?.approach);
        motion.x = on ? on.x : own.x;
        motion.z = on ? on.z : own.z;
        motion.yaw = state.facing - (seat || bed ? frame.angle : 0);
        motion.floor = seat?.starter01 || bed?.rack ? 0 : state.room === 1 ? 0.052 : 0.068;
        motion.walk = motion.stride = 0;
        motion.feet = undefined;
        motion.gaze = 0;
      } else walking(state);
      const pose =
        state.pose === "sit" && !seat ? "sit-floor" : state.pose === "lie" && !bed ? "lie-floor" : state.pose;
      animatePose(motion, pose, clock);
      const load = carry(motion, clock, seat);
      actor.dress(motion, clock, seat, load);
      source = undefined;
      if (motion.carry) {
        if (load) {
          source = "support";
          mount.copy(load.origin);
          spin.copy(load.spin);
        } else if (actor.tea.scale.x > 0.3 && isCup(motion.carry)) {
          source = "tea";
          mount.copy(actor.tea.position);
          spin.copy(actor.tea.quaternion);
          actor.tea.scale.setScalar(0.00001);
          actor.brew.scale.setScalar(0.00001);
        } else {
          const hand = actor.hands[1]!;
          source = "hand";
          mount.set(0.074, -0.021, -0.009).applyQuaternion(hand.quaternion).add(hand.position);
          spin.identity();
        }
      }
      if (still && (seat || bed) && state.frame.moved) state.frame.place(actor.base);
    }
    const matrix = new T.Matrix4();
    function hold(): Held | undefined {
      if (!source) return;
      actor.base.updateMatrixWorld(true);
      matrix.compose(mount, spin, unit).premultiply(actor.base.matrixWorld);
      return { mode: source, matrix };
    }
    return { base: actor.base, update, motion, ground: actor.ground, key, faceKey, hold, setMark: actor.setMark };
  }
  type Avatar = ReturnType<typeof build>;
  const actors = new Map<string, Avatar>();
  const visible = new Map<string, T.Group>();
  function retire(id: string) {
    const item = actors.get(id);
    if (!item) return;
    item.base.removeFromParent();
    item.base.traverse((object) => {
      if (object instanceof T.Mesh || object instanceof T.Points) {
        if (object instanceof T.InstancedMesh) object.dispose();
        object.geometry.dispose();
        if (object.material !== cloth && object.material !== shadow) object.material.dispose();
      } else if (object instanceof T.Sprite) object.material.dispose();
    });
    actors.delete(id);
    visible.delete(id);
  }

  let director: Director | undefined;
  let cast: Cast | undefined;
  let world: WorldSnapshot | undefined;
  let roster: ReadonlySet<string> | undefined;
  const bound: { actor: Avatar; state: FigureState; seat?: Seat; bed?: Motion["bed"] }[] = [];
  let boundTo: unknown;

  // The fitted seat of today's cabin where the world's place is one, else a plain cushion.
  function seatOf(state: FigureState) {
    const at = state.support;
    if (at?.kind !== "seat") return;
    for (const seat of director!.routes.seats.values())
      if (seat.room === state.room && Math.hypot(seat.x - at.x, seat.z - at.z) < PLACE) return seat;
    return {
      id: at.place,
      room: state.room,
      kind: "desk" as const,
      x: at.x,
      y: at.y,
      z: at.z,
      angle: at.facing,
      hip: at.y + 0.065,
      approach: at.approach,
    };
  }
  function bedOf(state: FigureState) {
    const at = state.support;
    if (at?.kind !== "bed") return;
    return (
      berths.find((b) => Math.hypot(b.x - at.x, b.z - at.z, b.y - at.y) < PLACE) ?? {
        id: at.place,
        x: at.x,
        y: at.y,
        z: at.z,
        mat: at.y < 0.3,
        upper: at.y > 1.2,
        rack: false,
      }
    );
  }

  // One body per person aboard. Renaming a person does not rebuild their rig.
  function bind(states: readonly FigureState[]) {
    for (const id of actors.keys())
      if (!states.some((s) => s.id === id && (!roster || roster.has(id)))) retire(id);
    bound.length = 0;
    for (const state of states) {
      const id = state.id;
      if (roster && !roster.has(id)) continue;
      const person = world!.people.find((p) => p.id === id)!;
      const base = cast?.[id];
      const profile: Profile = {
        ...base,
        ...(person.progress ? { level: person.progress.level } : {}),
        ...(person.biography ? { wardrobeStyle: person.biography.wardrobeStyle } : {}),
        tidiness: person.traits.tidiness,
      };
      const faceKey = [base?.portrait, base?.gender, base?.skin, base?.hair, base?.style, base?.beard].join("/");
      const key = [faceKey, profile.level ?? 1, profile.wardrobeStyle ?? "", profile.tidiness].join("/");
      let actor = actors.get(id);
      if (actor?.key !== key) {
        retire(id);
        actor = build(id, profile, key, faceKey);
        actors.set(id, actor);
        visible.set(id, actor.base);
      }
      actor.setMark(marks.slot(profile.providerMark));
      // Fitted once per snapshot.
      bound.push({ actor, state, seat: seatOf(state), bed: bedOf(state) });
    }
  }
  const items = new Items(parent);
  const held = (id: string) => actors.get(id)?.hold();

  function advance(time: number, rosterIds?: ReadonlySet<string>, profiles?: Cast, snapshot?: WorldSnapshot) {
    if (!director) return;
    if (!snapshot) {
      for (const id of actors.keys()) retire(id);
      items.update([], held);
      return;
    }
    const states = director.advance(time, snapshot);
    if (boundTo !== snapshot || cast !== profiles || roster !== rosterIds) {
      boundTo = snapshot;
      world = snapshot;
      cast = profiles;
      roster = rosterIds;
      bind(states);
    }
    for (const roll of bedclothes.rolls.values()) roll.visible = false;
    for (const cover of bedclothes.covers.values()) cover.visible = false;
    for (const item of bound) {
      const { actor, state } = item;
      const seat = state.pose === "sit" ? item.seat : undefined;
      const bed = state.pose === "lie" ? item.bed : undefined;
      actor.update(state, time, seat, bed);
      actor.ground();
      if (bed && state.settled > 0.01) cover(bed, actor, state);
    }
    items.update(director.things, held);
  }
  function cover(bed: NonNullable<Motion["bed"]>, actor: Avatar, state: FigureState) {
    const quilt = bedclothes.covers.get(bed.id);
    if (!quilt) return;
    const { frame, settled } = state;
    const roll = bedclothes.rolls.get(bed.id);
    if (roll) {
      roll.position.set(bed.x, bed.y - 0.0335, bed.z);
      // Roll out from the pillow end and stow in reverse on rising.
      const spread = smooth(settled, 0, 0.24);
      roll.scale.x = spread;
      roll.position.x += 0.955 * (1 - spread);
      roll.rotation.y = 0;
      frame.place(roll);
      roll.visible = true;
    }
    // Draw the quilt from the foot of the berth. Never scale its
    // height through the sleeper's knees while the legs are tucking in.
    const pull = smooth(settled, 0.879, 0.998);
    quilt.visible = pull > 0;
    if (!quilt.visible) return;
    const p = actor.base.position;
    const z = frame.moved ? frame.local(p.x, p.z).z : p.z;
    quilt.position.set(bed.x - 0.94 * (1 - pull), bed.y + 0.041, z);
    quilt.scale.set(pull, 1 + 0.119 * sin(pull * PI), 1);
    quilt.rotation.y = 0;
    frame.place(quilt);
  }
  return {
    advance,
    actors: visible as ReadonlyMap<string, T.Group>,
    seats: (): readonly SeatLocation[] => director?.seats() ?? [],
    items: () => items,
    locate(x: number, z: number) {
      return director?.locate(x, z);
    },
    configure(ids: ReadonlySet<number>, layout: Layout) {
      director = new Director(ids, layout);
      boundTo = undefined;
    },
    report(
      language = languageFor(typeof document === "undefined" ? undefined : document.documentElement.lang),
    ): readonly Sailor[] {
      return bound.map(({ state }) => {
        const person = world!.people.find((p) => p.id === state.id)!;
        return {
          id: state.id,
          name: cast?.[state.id]?.name || personName(state.id, person.name, language),
          room: roomName(state.room, language),
          action: [person.doing, person.work?.title].filter(Boolean).join(" · "),
          working: state.working,
          level: person.progress?.level,
        };
      });
    },
  };
}
