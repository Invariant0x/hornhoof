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
import { bunks } from "./posture";
import type { Seat, SeatLocation } from "./seats";
import * as T from "three";
import type { LifeSnapshotWithProfiles } from "../../../routines/contract/life";
import { Items, type Held } from "./items";
import { Watch, type Duty, type Motion, type Instruction } from "./watch";
import type { Layout } from "./routes";
import { group, texture, type V } from "#graphics";
import type { Tools } from "./parts";
import { slateDisplay, animate, isCup } from "./crew-animate";
import { bedding, steam } from "./crew-scenes";

import { stations, kettle, pot, type Role } from "./crew-stations";
const sides = [-1, 1] as const;
const { sin, cos, PI } = Math;
const vec = (x = 0, y = 0, z = 0) => new T.Vector3(x, y, z);
const clamp = T.MathUtils.clamp;
const smooth = T.MathUtils.smoothstep;
const graphite = 0x242321,
  brass = 0xba8650;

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

function props(f: Figure, role: Role) {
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
  const bowl = f.bone("prop-bowl");
  f.loft(
    0xaca79e,
    [
      [-0.044, 0.053, 0.053],
      [-0.033, 0.069, 0.069],
      [0.025, 0.117, 0.117],
      [0.038, 0.118, 0.118],
      [0.04, 0.109, 0.109],
      [0.026, 0.106, 0.106],
    ],
    16,
  );
  f.loft(
    0x9d5426,
    [
      [0.024, 0.104, 0.104],
      [0.029, 0.104, 0.104],
    ],
    16,
  );
  for (let i = 0; i < 7; i++)
    f.oval(
      i % 2 === 0 ? 0xe2bc6d : 0x80934d,
      0.064 * cos(2.2 * i),
      0.031,
      0.07 * sin(2.2 * i),
      0.019,
      0.01,
      0.014,
    );
  const spoon = f.bone("prop-spoon");
  f.oval(0xb3b8bc, 0, 0, 0, 0.031, 0.007, 0.019);
  f.cord(
    0xb6a28b,
    0.0065,
    [
      [0, 0, 0],
      [-0.014, 0.015, 0.026],
      [-0.025, 0.043, 0.159],
    ],
    6,
  );
  const item = f.bone("prop");
  if (role === "tech") {
    f.cord(
      0x55473c,
      0.025,
      [
        [-0.206, 0.189, 0.048],
        [-0.096, 0.086, 0.03],
      ],
      8,
    );
    f.cord(
      brass,
      0.023,
      [
        [-0.125, 0.12, 0.041],
        [-0.081, 0.074, 0.026],
      ],
      8,
    );
    f.cord(
      0x988779,
      0.012,
      [
        [-0.096, 0.084, 0.03],
        [0, 0, 0],
      ],
      7,
    );
    f.cord(
      graphite,
      0.009,
      [
        [-0.196, 0.175, 0.05],
        [-0.276, 0.198, 0.051],
        [-0.331, 0.12, 0.092],
        [-0.375, 0.054, 0.128],
        [-0.403, -0.028, 0.136],
        [-0.417, -0.046, 0.143],
      ],
      5,
    );
  }
  if (role === "engineer") {
    f.cord(
      0x918375,
      0.013,
      [
        [0, -0.154, 0],
        [0, 0.063, 0],
      ],
      6,
    );
    f.cord(
      0x4a3025,
      0.025,
      [
        [0, -0.077, 0],
        [0, 0.034, 0],
      ],
      7,
    );
    f.cord(
      brass,
      0.026,
      [
        [0, 0.048, 0],
        [0.087, 0.048, 0],
      ],
      7,
    );
  }
  if (role === "botanist") {
    // Compact moisture probe, withdrawn from the planter while walking.
    f.cord(
      0x514535,
      0.024,
      [
        [0, 0, 0],
        [0, 0.084, 0],
      ],
      8,
    );
    f.cord(
      0xac9871,
      0.009,
      [
        [0, 0.017, 0],
        [0.091, -0.137, 0],
      ],
      7,
    );
    f.oval(0x98bd7a, 0.008, 0.09, 0, 0.016, 0.01, 0.015);
  }
  return { item, tea, brew, bowl, spoon };
}

function member(
  parent: T.Group,
  role: Role,
  material: T.Material,
  shadow: T.Material,
  profile?: Profile,
  id: string = role,
) {
  const loc = stations[role];
  const base = group(parent, loc.x, loc.y, loc.z);
  base.name = role;
  const look = appearance(id, profile);
  const scale =
    (look.fine ? 0.974 : 1.019) * look.height;
  const level = loc.hip > 0.8 ? loc.hip : loc.hip / scale;
  base.scale.setScalar(scale);
  base.rotation.y = loc.yaw;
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
  const { item, tea, brew, bowl, spoon } = props(f, role);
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
  let hipHeight = level;
  hips.position.y = level;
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
    const breath = sin(t * 1.48 + loc.x) * 0.006;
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
    const phase = t * (1.03 + 0.074 * sin(loc.z)) + 0.18 * sin(t * 0.67) + Math.abs(loc.x);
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
      if (b === tea || b === brew || b === item || b === bowl || b === spoon) return;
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
    for (const b of [hips, body, head, neck, lids, pupil, tea, brew, item, bowl, spoon])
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
    item,
    tea,
    brew,
    bowl,
    spoon,
    pose,
    plant,
    grip,
    level,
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
export function people(parent: T.Group, t: Tools) {
  const display = slateDisplay();
  const marks = insignia();
  const cloth = uniform(marks.map),
    beds = bedding(parent);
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
  function build(role: Role, id: string, profile: Profile | undefined, key: string, faceKey: string) {
    const actor = member(parent, role, cloth, shadow, profile, id);
    actor.base.name = id;
    actor.base.visible = false;
    const animatePose = animate(actor, t, role, display);
    const carry = handling(actor, animatePose.slate);
    const handle = vec(-0.023, 0.039, 0.142).normalize(),
      grasp = vec(),
      shaft = vec();
    // A real item replaces the built-in cup or bowl. Its pose is taken from
    // that bone (or from the palm) after the whole body has been solved.
    const mount = vec(),
      spin = new T.Quaternion(),
      unit = vec(1, 1, 1);
    let source: Held["mode"] | undefined;
    function update(s: Motion, clock: number, talk: boolean, chair?: Seat) {
      animatePose(s, clock, talk, chair);
      const load = carry(s, clock, chair);
      actor.dress(s, clock, talk, chair, load);
      source = undefined;
      if (s.carry) {
        const seatedTable = chair?.kind === "table" && s.lifeDriven;
        const bone = seatedTable ? (isCup(s.carry) ? actor.tea : s.meal ? actor.bowl : undefined) : undefined;
        if (load) {
          source = "support";
          mount.copy(load.origin);
          spin.copy(load.spin);
        } else if (bone && bone.scale.x > 0.3) {
          source = bone === actor.tea ? "tea" : "bowl";
          mount.copy(bone.position);
          spin.copy(bone.quaternion);
          actor.tea.scale.setScalar(0.00001);
          actor.brew.scale.setScalar(0.00001);
          actor.bowl.scale.setScalar(0.00001);
        } else {
          const hand = actor.hands[1]!;
          source = "hand";
          mount.set(0.074, -0.021, -0.009).applyQuaternion(hand.quaternion).add(hand.position);
          spin.identity();
      }
      }
      if (s.meal && actor.spoon.scale.x > 0.3) {
        const hand = actor.hands[1]!,
          spoon = actor.spoon;
        grasp.set(0.074, -0.021, -0.009).applyQuaternion(hand.quaternion).add(hand.position);
        shaft.subVectors(grasp, spoon.position);
        const length = shaft.length();
        spoon.quaternion.setFromUnitVectors(handle, shaft.normalize());
        const fraction = spoon.scale.x;
        spoon.scale.setScalar(fraction * clamp(length / 0.149, 0.85, 1.25));
        spoon.position.copy(grasp).addScaledVector(shaft, -0.149 * spoon.scale.x);
      }
    }
    const matrix = new T.Matrix4();
    function hold(): Held | undefined {
      if (!source) return;
      actor.base.updateMatrixWorld(true);
      matrix.compose(mount, spin, unit).premultiply(actor.base.matrixWorld);
      return { mode: source, matrix };
    }
    return { base: actor.base, update, ground: actor.ground, key, faceKey, hold, setMark: actor.setMark };
  }
  type Avatar = ReturnType<typeof build>;
  const actors = new Map<string, Avatar>();
  const absent = new T.Group();
  absent.visible = false;
  const captain = new Set(["captain"]);
  let cast: Cast | undefined;
  let liveLife: LifeSnapshotWithProfiles | undefined;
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

  // One skinned body per existing passenger, never a bank of all the
  // available portraits. Renaming a person does not rebuild their rig.
  // Progression/style changes wait until a conversation ends so rigs never pop mid-talk.
  function bind(poses: Motion[], talk = false) {
    for (const id of actors.keys()) {
      if (!poses.some((s) => s.id === id)) retire(id);
    }
    for (const s of poses) {
      const lp = liveLife?.people.find((p) => p.id === s.id);
      const baseProfile = cast?.[s.id];
      const profile: Profile | undefined =
        baseProfile || lp
          ? {
              ...baseProfile,
              ...(lp?.progress?.level !== undefined ? { level: lp.progress.level } : {}),
              ...(lp?.biography?.wardrobeStyle ? { wardrobeStyle: lp.biography.wardrobeStyle } : {}),
              ...(lp?.traits?.tidiness !== undefined ? { tidiness: lp.traits.tidiness } : {}),
              ...(lp?.traits?.sociability !== undefined ? { sociability: lp.traits.sociability } : {}),
            }
          : undefined;
      const faceKey = baseProfile
        ? [
            s.role,
            baseProfile.portrait,
            baseProfile.gender,
            baseProfile.skin,
            baseProfile.hair,
            baseProfile.style,
            baseProfile.beard,
          ].join("/")
        : s.role;
      const key = profile
        ? [faceKey, profile.level ?? 1, profile.wardrobeStyle ?? "", profile.tidiness ?? ""].join("/")
        : faceKey;
      const current = actors.get(s.id);
      const mark = marks.slot(profile?.providerMark);
      current?.setMark(mark);
      if (current?.key === key) continue;
      if (current && current.faceKey === faceKey && (talk || !!s.meeting || lp?.activity === "chat")) continue;
      retire(s.id);
      const actor = build(s.role, s.id, profile, key, faceKey);
      actor.setMark(mark);
      actors.set(s.id, actor);
      visible.set(s.id, actor.base);
    }
  }
  const items = new Items(parent, display);
  const vapour = group(parent);
  const haze = steam(vapour);
  const omitted = new Set<string>();
  const commands = new Map<string, Instruction>();
  const visible = new Map<string, T.Group>();
  let watch: Watch | undefined;
  let activeRoster: ReadonlySet<string> | undefined;
  let invited: string[] = [];

  function advance(
    time: number,
    talk: boolean,
    duty: Duty = "work",
    workingIds?: ReadonlySet<string>,
    rosterIds?: ReadonlySet<string>,
    profiles?: Cast,
    life?: LifeSnapshotWithProfiles,
  ) {
    if (!watch) return;

    cast = profiles;
    liveLife = life;
    activeRoster = rosterIds ?? (duty === "offline" ? captain : undefined);
    watch.advance(time, duty, workingIds, activeRoster, life);
    const poses = watch.poses();
    bind(poses, talk);
    vapour.visible = false;
    for (const roll of beds.rolls.values()) roll.visible = false;
    for (const cover of beds.covers.values()) cover.visible = false;
    for (const s of poses) {
      const actor = actors.get(s.id)!;
      // A travelling actor is already in deck coordinates. Poses involving
      // furniture, tools and food are solved in their authored room frame,
      // then placed as a unit so the actual skinned hand targets move too.
      const frame = watch.frame(s.room);
      if (frame.moved && s.site) {
        const source = frame.local(s.x, s.z);
        actor.update({ ...s, ...source, yaw: s.yaw - frame.angle }, time, talk, watch.chair(s.site));
        frame.place(actor.base);
      } else actor.update(s, time, talk, watch.chair(s.site));
      actor.ground();
      if (s.id === "cook" && s.working && (s.site === "kettle" || s.site === "range")) {
        vapour.visible = true;
        vapour.position.set(...(s.site === "range" ? pot : kettle));
        vapour.rotation.y = 0;
        frame.place(vapour);
      }
      const cover = beds.covers.get(s.site);
      if (cover && s.settled > 0.01) {
        const roll = beds.rolls.get(s.site);
        const anchor = bunks[s.site as keyof typeof bunks];
        if (roll) {
          roll.position.set(anchor.x, anchor.y - 0.0335, anchor.z);
          // Roll out from the pillow end and stow in reverse on rising.
          const spread = smooth(s.settled, 0, 0.24);
          roll.scale.x = spread;
          roll.position.x += 0.955 * (1 - spread);
          roll.rotation.y = 0;
          frame.place(roll);
          roll.visible = true;
        }
        // Draw the quilt from the foot of the berth. Never scale its
        // height through the sleeper's knees while the legs are tucking in.
        const pull = smooth(s.settled, 0.879, 0.998);
        cover.visible = pull > 0;
        if (cover.visible) {
          const p = actor.base.position;
          const z = frame.moved ? frame.local(p.x, p.z).z : p.z;
          const arch = sin(pull * PI);
          cover.position.set(anchor.x - 0.94 * (1 - pull), anchor.y + 0.041, z);
          cover.scale.set(pull, 1 + 0.119 * arch, 1);
          cover.rotation.y = 0;
          frame.place(cover);
        }
      }
    }
    if (vapour.visible) haze(time);
    items.update(life ? watch.itemPlaces() : [], (id) => actors.get(id)?.hold());
  }
  return {
    get mira() {
      return visible.get("mira") ?? absent;
    },
    waiting: (): readonly string[] => watch?.waiting() ?? [],
    advance,
    actors: visible as ReadonlyMap<string, T.Group>,
    seats: (): readonly SeatLocation[] => watch?.seats() ?? [],
    gather(ids: readonly string[]) {
      invited = [...new Set(ids)];
      return watch?.gather(invited) ?? { joined: [], waiting: invited.slice() };
    },
    patrol(id: string) {
      return watch?.patrol(id) ?? false;
    },
    command(id: string, instruction: Instruction) {
      if (!watch?.command(id, instruction)) return false;
      invited = invited.filter((v) => v !== id);
      if (instruction.type === "resume") commands.delete(id);
      else commands.set(id, instruction);
      return true;
    },
    exitPoint: () => watch?.exitPoint() ?? { x: 2.582, z: 4.181 },
    remove(id: string) {
      if (!actors.has(id) && !watch?.waiting().includes(id)) return;
      omitted.add(id);
      invited = invited.filter((v) => v !== id);
      retire(id);
      commands.delete(id);
      watch?.remove(id);
    },
    recruit(id: string) {
      if (!omitted.delete(id)) return false;
      watch?.recruit(id);
      return true;
    },
    items: () => items,
    configure(ids: ReadonlySet<number>, layout: Layout, life?: LifeSnapshotWithProfiles) {
      liveLife = life;
      watch = new Watch(ids, layout, watch);
      watch.life(life);
      watch.syncRoster(activeRoster);
      for (const actor of actors.values()) actor.base.visible = false;
      for (const id of omitted) watch.remove(id);
      const poses = watch.poses();
      for (const s of poses) {
        const id = s.id;
        const instruction = commands.get(id);
        if (instruction && !watch.command(id, instruction)) commands.delete(id);
      }
      if (invited.length) watch.gather(invited);
      // The first frame uses the caller's time, including after reconfiguration.
    },
    report: (
      language = languageFor(
        typeof document === "undefined" ? undefined : document.documentElement.lang,
      ),
    ) => watch?.report(language, cast) ?? [],
  };
}
