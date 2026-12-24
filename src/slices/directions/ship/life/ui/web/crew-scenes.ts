// The scenes the crew act out at their stations: the helm, meals, the workshop, the garden and repairs.
import type { Seat } from "./seats";
import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { group, texture, type V } from "#graphics";
import type { Tools } from "./parts";
import { bunks } from "./posture";
import { hatch } from "./crew-stations";
import type { Actor } from "./crew";

const sides = [-1, 1] as const;
const { sin, cos, PI } = Math;
const vec = (x = 0, y = 0, z = 0) => new T.Vector3(x, y, z);
const clamp = T.MathUtils.clamp;
const blend = T.MathUtils.lerp;
const smooth = T.MathUtils.smoothstep;

export function anchor(p: Actor, point: V) {
  const root = p.base;
  return vec(...point)
    .sub(root.position)
    .applyQuaternion(root.quaternion.clone().invert())
    .divideScalar(p.scale);
}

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

export function eat(p: Actor) {
  const mouth = vec();
  return (time: number, seat: Seat, base = 0.044 * p.scale) => {
    const cycle = (time + 0.22 * sin(time * 0.53)) % 8.7;
    const lift = smooth(cycle, 0.36, 1.97) * (1 - smooth(cycle, 2.43, 3.85));
    const service = seat.service!;
    const far = service.tray !== undefined;
    const back = service.setback;
    const tray = service.tray ?? 0.304 * p.scale - back;
    const lateral = far ? 0 : -0.027;
    p.pose(
      time,
      (far ? 0.285 : 0.049) + (far ? 0.028 : -0.03) * lift,
      0.311 - 0.14 * lift,
      0.052 * cos(time * 0.63) * (1 - lift),
      0,
      0,
      0,
      back / p.scale,
    );
    mouth.set(0.134, -0.067, 0.004).applyQuaternion(p.head.quaternion).add(p.head.position);
    const height =
      ((far ? service.top + base : seat.hip + 0.443 + 0.006 * sin(time * 1.4)) -
        p.base.position.y) /
      p.scale;
    if (!far) p.bowl.scale.multiplyScalar(0.736);
    p.bowl.position.set(tray / p.scale, height, lateral / p.scale);
    const scoop = height + 0.044 + 0.029 * Math.sin(lift * Math.PI);
    p.spoon.position
      .set((tray - 0.046 + 0.009 * cos(2 * time)) / p.scale, scoop, (lateral + 0.004) / p.scale)
      .lerp(mouth, lift);
    p.spoon.position.y += (far ? 0.087 : 0.057) * Math.sin(lift * Math.PI);
    // The bowl rests on the measured table. The support hand is always
    // outside its rim; the spoon handle approaches from the opposite side.
    p.grip(
      -1,
      (tray - (far ? 0.074 : 0.025)) / p.scale,
      height + (far ? 0.023 : -0.053),
      (lateral - (far ? 0.156 : 0.046)) / p.scale,
      far ? -0.08 : 0.425,
      -0.122,
      far ? -0.476 : -1.83,
    );
    p.grip(
      1,
      p.spoon.position.x - 0.004 + 0.031 * lift,
      p.spoon.position.y + (far ? 0.057 : 0.001),
      p.spoon.position.z + (far ? 0.163 : 0.157),
      far ? 0.094 + 0.044 * lift : 0.917 + 0.178 * lift,
      0.401 + 0.756 * lift,
      0.496,
    );
    for (const side of sides) p.plant(side, 0.357 + 0.038 * side, 0.1, side * 0.122);
  };
}

export function galley(p: Actor) {
  // Both stoves face -Z. The cook checks the lid or reaches towards a
  // switch on the counter instead of stirring through a closed vessel.
  return (t: number, atRange: boolean) => {
    const phase = (t + 0.54 * cos(t * 0.723)) % 14;
    const check = smooth(phase, 0.27, 1.78) * (1 - smooth(phase, 3.83, 5.63));
    const side = sin(t * 0.65);
    p.pose(
      t,
      0.278 + 0.091 * check + 0.017 * side,
      0.416 - 0.14 * check,
      0.22 * side * (1 - check),
      -0.077 * check,
    );
    const height = (atRange ? 1.419 : 1.523) / p.scale;
    const reach = (atRange ? 0.797 : 0.734) / p.scale;
    p.grip(
      1,
      blend(0.474, reach, check),
      blend(1.039 + 0.047 * side, height, check),
      blend(0.219 + 0.077 * side, 0.048, check),
      -0.25,
      0.2,
      0.37,
    );
    p.grip(-1, 0.476 - 0.043 * side, 0.984 + 0.019 * side, -0.21, -0.139, -0.127, -0.56);
    p.plant(1, -0.078, 0.1, 0.13);
    p.plant(-1, 0.075, 0.1, -0.134);
  };
}

export function workshop(p: Actor) {
  return (t: number) => {
    const turn = 0.81 * sin(1.77 * t);
    p.pose(
      t,
      0.296 + 0.03 * cos(t * 1.33),
      0.46 + 0.028 * sin(t * 1.26),
      0.09 + 0.14 * cos(t * 0.74),
      0.029 * turn,
    );
    for (const s of sides) p.plant(s, 0.121 * s, 0.1, 0.152 * s);
    p.item.position.set(0.469, 1.018, 0.119);
    p.item.rotation.x = turn;
    p.grip(1, 0.47, 1.016 - 0.043 * cos(turn), 0.12 - 0.043 * sin(turn), -0.34, 0.24, 0.82);
    p.grip(-1, 0.546, 1.16 + 0.025 * sin(t), -0.097, -0.033, -0.13, -0.93);
  };
}

export function gardening(p: Actor) {
  return (t: number, low: boolean) => {
    const wave = sin(t * 1.722);
    const lean = low ? 0.438 : 0.209;
    p.pose(
      t,
      lean + 0.026 * wave,
      lean + 0.12 + 0.07 * cos(t * 0.91),
      -0.19 * sin(t * 0.71),
      0.08 * wave,
    );
    for (const s of sides) {
      p.plant(s, s * 0.074, 0.1, s * 0.122);
      const range = 0.579 + 0.041 * cos(t * 1.562 + s);
      const height = (low ? 0.89 : 1.21) / p.scale + 0.043 * sin(t * 2 + s);
      const depth = s * 0.147 + 0.089 * cos(t * 0.729);
      p.grip(s, range, height, depth, -0.08, s * 0.36, s * 1.07);
      if (s > 0) p.item.position.set(range, height - 0.025, depth - 0.019);
    }
  };
}

export function repair(p: Actor, t: Tools) {
  const target = anchor(p, hatch);

  const flare = t.glow(p.item, 0xc4e2ff, [0, 0.023, 0], 0.52, 0);
  const arc = t.lamp(p.item, [0, 0.056, 0], 0x8acbff, 0, 1.24);
  const points = new T.BufferGeometry();
  const sparks = new T.BufferAttribute(new Float32Array(24 * 3), 3);
  sparks.setUsage(T.DynamicDrawUsage);
  points.setAttribute("position", sparks);
  points.boundingSphere = new T.Sphere(vec(), 0.7);
  const light = new T.PointsMaterial({
    color: 0xffba66,
    size: 0.135,
    transparent: true,
    depthWrite: false,
    blending: T.AdditiveBlending,
  });
  p.item.add(new T.Points(points, light));
  return (time: number) => {
    p.pose(
      time,
      0.885 + 0.032 * sin(time * 1.5),
      0.882 + 0.067 * cos(time * 2.1),
      0.068 * sin(time),
      -0.05,
    );
    for (const s of sides) p.plant(s, -0.084, 0.216, s * 0.143, -1.36, 0, true);
    const pulse = Math.max(0, sin(1.52 * time)) ** 4;
    const x = target.x + 0.042 * cos(time * 0.68),
      z = target.z + 0.009 * sin(time);
    const y = target.y + 0.012;
    p.item.position.set(x, y, z);
    p.grip(1, x - 0.164, y + 0.16, z + 0.052, -0.66, 0.19, 0.56);
    p.grip(-1, 0.584, 0.165, -0.202, -0.47, -0.09, -0.16);
    arc.intensity = pulse * (0.75 + 0.35 * sin(time * 37));
    flare.material.opacity = 0.89 * pulse;
    light.opacity = 0.91 * pulse;
    if (pulse > 0.005) {
      for (let i = 0; i < sparks.count; i++) {
        const age = (time * 2.31 + 0.293 * i) % 1;
        const h = Math.max(0, age * (0.86 + 0.29 * cos(i) - 1.46 * age));
        sparks.setXYZ(i, h > 0 ? 0.34 * sin(i * 7) * age : 0, h, h > 0 ? 0.42 * cos(i * 7) * age : 0);
      }
      sparks.needsUpdate = true;
    }
  };
}

export function steam(parent: T.Group) {
  const cluster = group(parent);
  const mist = texture(64, 64, (c) => {
    const grad = c.createRadialGradient(32, 32, 0, 32, 32, 32);
    grad.addColorStop(0, "#ffffffe6");
    grad.addColorStop(0.53, "#ffffff68");
    grad.addColorStop(1, "#ffffff00");
    c.fillStyle = grad;
    c.fillRect(0, 0, 64, 64);
  });
  const puffs = Array.from({ length: 6 }, () => {
    const puff = new T.Sprite(
      new T.SpriteMaterial({
        map: mist,
        color: 0xffe0bc,
        transparent: true,
        depthWrite: false,
      }),
    );
    cluster.add(puff);
    return puff;
  });
  return (time: number) => {
    puffs.forEach((puff, i) => {
      const life = (time * 0.39 + i / puffs.length) % 1;
      const x = sin(i * 16.45 + life * 7.1) * 0.051;
      puff.position.set(x - 0.057 * life, 0.516 * life, 0.047 * cos(life * 6.4 + i));
      puff.scale.set(0.11 + 0.25 * life, 0.18 + 0.22 * life, 1);
      puff.material.opacity = (1 - life) * 0.215 * smooth(life, 0, 0.18);
    });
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
