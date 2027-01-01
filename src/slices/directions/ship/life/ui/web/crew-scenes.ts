// The scenes a seated figure acts out, and the cloth of the berths.
import type { Seat } from "./seats";
import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { texture } from "#graphics";
import { bunks } from "./posture";
import type { Actor } from "./crew";

const sides = [-1, 1] as const;
const vec = () => new T.Vector3();
const { sin, cos, PI } = Math;
const clamp = T.MathUtils.clamp;
const blend = T.MathUtils.lerp;
const smooth = T.MathUtils.smoothstep;

export function helm(p: Actor) {
  let turn = 0,
    last = 0;
  return (t: number, talk: boolean, sideControls = false) => {
    const dt = clamp(t - last, 0, 0.12);
    last = t;
    turn = blend(turn, talk ? 1 : 0, 1 - Math.exp(-dt * 4));
    const glance = 0.25 * sin(0.67 * t) + 0.12 * sin(1.13 * t);
    p.pose(
      t,
      0.151 + 0.022 * sin(1.37 * t),
      0.035 + 0.053 * sin(1.1 * t) - (0.13 + 0.04 * cos(3.2 * t)) * turn,
      blend(glance, -1.38, turn),
      -0.12 * turn,
    );
    for (const s of sides) {
      const tap = Math.max(0, sin(t * 4.7 + s * 1.8)) ** 4;
      if (sideControls) {
        // Port throttle and starboard stick are attached to the armrests.
        p.plant(s, 0.377 / p.scale, 0.1, (s * 0.148) / p.scale);
        p.grip(
          s, 0.319 / p.scale, ((s < 0 ? 0.808 : 0.852) + 0.004 * tap) / p.scale,
          (0.342 * s) / p.scale, s < 0 ? -0.28 : 0.18, -0.27 * s, 0.74 * s,
        );
        continue;
      }
      p.plant(s, 0.442 + 0.052 * s, 0.1, s * 0.147);
      const reach = (0.616 + 0.026 * cos(t * 1.1 + s * 2)) / p.scale;
      p.grip(
        s,
        reach,
        (1.081 - p.base.position.y + 0.011 * tap) / p.scale,
        0.148 * s + 0.027 * cos(t * 1.38 + s),
        -0.119,
        0.095 * s,
        0.073 * s,
      );
    }
  };
}

export function breakfast(p: Actor) {
  const mug = p.tea,
    mouth = vec(),
    rim = vec();
  return (t: number, seat: Seat) => {
    const phase = (t + 2) % 18.7;
    const sip = smooth(phase, 0.22, 2.23) * (1 - smooth(phase, 4.24, 6.38));
    const tilt = 0.006 + 0.32 * smooth(phase, 1.53, 2.59) * (1 - smooth(phase, 4.11, 4.98));
    const gaze = 0.24 * sin(t * 0.65) * (1 - sip);
    const hold = seat.service!.setback;
    const retreat = hold / p.scale;
    p.pose(t, 0.041 - 0.073 * sip + 0.009 * sin(t * 1.38), 0.144 + 0.077 * sip, gaze, 0, 0, 0, retreat);
    mug.rotation.z = tilt;
    mouth.set(0.116, -0.065, 0).applyQuaternion(p.head.quaternion).add(p.head.position);
    rim.set(-0.064, 0.063, 0).applyQuaternion(mug.quaternion);
    const y = (seat.hip + 0.469 - p.base.position.y) / p.scale;
    mug.position.set(0.293 - retreat, y + 0.005 * sin(t * 1.1), 0.009).lerp(mouth.sub(rim), sip);
    mug.position.y += 0.037 * sin(Math.PI * sip);
    const fill = 0.038 - 0.003 * sip;
    p.brew.scale.copy(mug.scale);
    p.brew.scale.x /= cos(tilt);
    p.brew.position
      .set(-fill * Math.tan(tilt), fill, 0)
      .multiply(mug.scale)
      .add(mug.position);
    for (const s of sides) {
      p.plant(s, 0.377 - retreat * 0.5 + 0.038 * s, 0.1, s * 0.123);
      p.grip(
        s,
        mug.position.x - 0.016,
        mug.position.y - 0.023,
        (s > 0 ? 0.095 : -0.079) + mug.position.z,
        0.63 + 0.412 * sip,
        0.233 * s,
        s * 1.34,
      );
    }
  };
}

// Emergency mats leave the companionway and the route to the helm open.
// They are deployed individually, only while the corresponding spot is used.
export function bedding(parent: T.Group) {
  const rolls = new Map<string, T.Group>();
  const roll = new T.Group();
  const mat = new T.Mesh(
    new RoundedBoxGeometry(1.91, 0.067, 0.645, 2, 0.027),
    new T.MeshStandardMaterial({ color: 0x415463, roughness: 0.95 }),
  );
  roll.add(mat);
  const ticking = new RoundedBoxGeometry(0.423, 0.105, 0.506, 4, 0.051);
  const seam = ticking.getAttribute("position");
  for (let i = 0; i < seam.count; i++) {
    const x = seam.getX(i), z = seam.getZ(i);
    const hollow = Math.exp(-((x / 0.133) ** 2 + (z / 0.145) ** 2));
    seam.setY(i, seam.getY(i) - 0.024 * hollow + 0.003 * sin(48 * x + 37 * z));
  }
  ticking.computeVertexNormals();
  const pillow = new T.Mesh(ticking, new T.MeshStandardMaterial({ color: 0xc8ac86, roughness: 0.89 }));
  pillow.position.set(0.682, 0.083, 0);
  roll.add(pillow);
  // Soft arched covers meet the sides of the existing cushions.
  const vertices: number[] = [],
    faces: number[] = [];
  const thread: number[] = [],
    uvs: number[] = [];
  const columns = 64,
    rows = 32;
  for (let i = 0; i <= columns; i++)
    for (let j = 0; j <= rows; j++) {
      const u = i / columns,
        v = (j * 2) / rows - 1;
      const x = -0.94 + 1.301 * u;
      const h = 0.331 + 0.022 * cos(u * PI * 4) + 0.041 * u - 0.101 * smooth(u, 0.866, 0.999);
      const height = h * Math.pow(Math.max(0, 1 - Math.abs(v) ** 4.24), 0.517);
      const seam = Math.pow(Math.abs(cos(u * PI * 8)), 18);
      const bound = i === columns || j === 0 || j === rows;
      const y =
        height +
        0.009 * sin(28 * u + v * 1.7) +
        0.005 * cos(21 * v - 8 * u) -
        0.011 * cos(26 * u + 3 * v) -
        0.011 * seam +
        0.018 * (i === columns - 1 ? 1 : 0) -
        0.019 * Math.pow(1 - u, 8);
      vertices.push(x, y, 0.362 * v * (0.95 + 0.05 * u));
      uvs.push(u, (v + 1) * 0.5);
      const ao = 0.62 + 0.38 * smooth(height, 0, 0.21);
      const value = ao * (bound ? 0.76 : 1.18 - 0.245 * seam + 0.063 * sin(7 * u + v * 11));
      thread.push(value, value, value);
      if (i && j) {
        const b = i * (rows + 1) + j;
        faces.push(b - rows - 2, b - rows - 1, b, b - rows - 2, b, b - 1);
      }
    }
  // The same stitched cotton is shared by the emergency rolls and berths.
  const cotton = texture(768, 384, (c) => {
    c.fillStyle = "#f7f4eb";
    c.fillRect(0, 0, 768, 384);
    for (let j = 0; j < 384; j += 2) {
      c.fillStyle = j % 4 === 0 ? "#553f3226" : "#34261a16";
      c.fillRect(0, j, 768, 1);
    }
    for (let i = 0; i < 768; i += 3) {
      c.fillStyle = "#4f3d3020";
      c.fillRect(i, 0, 1, 384);
    }
    c.fillStyle = "#b7a188";
    c.fillRect(718, 0, 50, 384);
    c.fillStyle = "#685949";
    c.fillRect(705, 0, 6, 384);
    c.strokeStyle = "#342b23ac";
    c.lineWidth = 2;
    c.setLineDash([4, 3]);
    for (let i = 0; i <= 8; i++) {
      c.beginPath();
      c.moveTo(i * 96 + 2, 0);
      c.lineTo(i * 96 + 2, 384);
      c.stroke();
    }
    c.strokeStyle = "#f7e9c9";
    c.strokeRect(5, 5, 757, 374);
  });
  const cloth = new T.BufferGeometry();
  cloth.setAttribute("position", new T.Float32BufferAttribute(vertices, 3));
  cloth.setAttribute("color", new T.Float32BufferAttribute(thread, 3));
  cloth.setAttribute("uv", new T.Float32BufferAttribute(uvs, 2));
  cloth.setIndex(faces);
  cloth.computeVertexNormals();
  const covers = new Map<string, T.Mesh>();
  for (const [id, location] of Object.entries(bunks)) {
    if (id === "starterBunk") continue; // Its pillow and quilt are part of the deployed berth.
    if (id.startsWith("spare")) {
      const bed = roll.clone();
      bed.name = "mat/" + id;
      bed.position.set(location.x, location.y - 0.0335, location.z);
      bed.visible = false;
      rolls.set(id, bed);
      parent.add(bed);
    }
    const quilt = new T.Mesh(
      cloth,
      new T.MeshStandardMaterial({
        color:
          id === "spareTop" || id === "spare01Aft"
            ? 0x6a4e3b
            : id === "spareMid" || id === "spare01Mid"
              ? 0x40564b
              : id.startsWith("spare")
                ? 0x475e70
                : id.startsWith("left")
                  ? 0x905438
                  : 0x586954,
        map: cotton,
        roughness: 0.936,
        side: T.DoubleSide,
        vertexColors: true,
      }),
    );
    quilt.name = "quilt/" + id;
    quilt.position.set(location.x, location.y + 0.041, location.z);
    quilt.visible = false;
    covers.set(id, quilt);
    parent.add(quilt);
  }
  return { rolls, covers };
}
