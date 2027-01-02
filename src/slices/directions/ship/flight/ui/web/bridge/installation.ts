import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { texture } from "#graphics";
import { activeRooms, isPresent } from "./assembly";
import { corridorHalf, normals, portsById, rotated, worldPort, type Placement } from "./docking";
import type { Link, Plan } from "./plan";

// A flush side attachment can have trim outside its pressure envelope.
// Cut only the overlap with the neighbouring aft corridor, in the side
// room's source coordinates. Neither the saved socket nor the room moves.
function sternIntersection(plan: Plan, joints: readonly Link[]) {
  const rear = joints.find((l) => l.outlet === "1.0");
  const side = joints.find((l) => l.outlet === "1.2");
  if (!rear || !side || Math.abs(side.end[1] - side.start[1]) > 0.46) return;
  const room = plan.rooms.find((r) => r.id === side.b);
  if (!room?.source) return;
  const x0 = rear.end[0] - 0.24;
  const x1 = rear.start[0] + 0.36;
  const half = corridorHalf(rear.outlet);
  const length = (x1 - x0) * 0.5;
  const turn = room.turn ?? 0;
  const [dx, dy] = rotated([(x0 + x1) * 0.5 - room.x, rear.start[1] - room.y], (4 - turn) % 4);
  return {
    owner: side.b,
    inlet: side.inlet,
    window: new T.Vector4(room.source.x + dx, -room.source.y - dy, turn % 2 ? half : length, turn % 2 ? length : half),
  };
}

// Only physical joints remove caps. An unrelated room with the old neighbour's
// catalogue number must not unseal a wall. A refit depends on service availability.
export function install(
  plan: Plan,
  coatings: T.ShaderMaterial[],
  pending?: Placement,
  show = false,
  blocked: ReadonlySet<number> = new Set(),
) {
  const base = activeRooms({ ...plan, ids: [...plan.base] });
  const active = activeRooms(plan);
  const placed = plan.rooms.filter((r) => r.source && active.has(r.id));
  if (pending && show) placed.push(pending.room);
  const custom = new Set(placed.map((r) => r.id));
  // Factory walkways and user walkways now share the same pressurised model.
  const passages = new Set(plan.links.filter((l) => !l.custom && !l.builtIn).map((l) => l.a * 256 + l.b));
  const joints = plan.links.filter((link) => link.custom);
  const reserved = new Set(pending ? [pending.out.key, ...pending.additional.map((l) => l.outlet)] : []);
  const uncap = new Set<string>();
  const used = new Set(joints.flatMap((l) => [l.outlet, l.inlet]));
  for (const id of blocked) {
    if (id === 10 || id === 17) uncap.add(id + "/3");
    if (id === 3) uncap.add("3/9");
  }
  const windows = new Map<number, T.Vector4[]>();
  for (const id of plan.ids.concat(pending && show ? [pending.room.id] : [])) {
    for (const port of portsById.get(id)!) {
      const marked = used.has(port.key);
      if (!marked) continue;
      if (port.peer) uncap.add(id + "/" + port.peer);
      const [x, y] = port.point;
      const horizontal = port.direction % 2 === 0;
      // Port 1.2 retains its original plane. The pressure wall now runs
      // 241 mm inboard and its two inset panels clear the same opening.
      const depth = port.key === "1.2" ? 0.76 : 0.47;
      const list = windows.get(id) ?? [];
      list.push(new T.Vector4(x, -y, horizontal ? depth : 0.74, horizontal ? 0.74 : depth));
      windows.set(id, list);
    }
  }
  const overlap = sternIntersection(plan, joints);
  if (overlap) {
    const list = windows.get(overlap.owner) ?? [];
    if (list.length < 4) list.push(overlap.window);
    windows.set(overlap.owner, list);
  }
  for (const material of coatings) {
    const poses = material.uniforms.poses!.value as T.Vector4[];
    const doors = material.uniforms.doors!.value as T.Vector4[];
    const moving = material.uniforms.moving!.value as number[];
    for (const p of poses) p.set(1, 0, 0, 0);
    moving.fill(0);
    // The pressure door and bell housings share one legacy cap tag. Clear
    // only the bells if a side branch obstructs them or welding begins.
    if (blocked.has(1) || reserved.has("1.0")) moving[1] = 1;
    for (const id of blocked) if (id === 9 || id === 18 || id === 19) moving[id] = 1;
    for (const p of doors) p.set(0, 0, 0, 0);
    for (const r of placed) {
      const [x, y] = rotated([r.source!.x, r.source!.y], r.turn!);
      const [c, s] = normals[r.turn!]!;
      poses[r.id]!.set(c, s, r.x - x, y - r.y);
      moving[r.id] = 1;
    }
    for (const [id, apertures] of windows) apertures.forEach((rect, i) => doors[4 * id + i]!.copy(rect));
  }
  return (id: number, gate: number) => {
    if (!active.has(id) && !custom.has(id)) return false;
    if (passages.has(id * 256 + gate)) return false;
    const peer = gate & 127;
    if ((id === 1 || id === 10) && (peer === 11 || peer === 12))
      return gate > 128 ? !active.has(peer) : active.has(peer);
    if (gate > 128 && uncap.has(id + "/" + peer)) return false;
    if (id === 10 && gate === 131 && (used.has("10.1") || reserved.has("10.1"))) return false;
    if (custom.has(id)) {
      if ((id === 10 || id === 17) && peer === 3) return false;
      return gate === 0 || gate > 128;
    }
    return isPresent(id, gate, base);
  };
}

// Certain sockets of the four original rooms open into integral vestibules.
// When the same room is free-standing, a local end plate closes each unused end.
export function fittings(parent: T.Group) {
  const caps = new T.Group();
  parent.add(caps);
  const grain = texture(256, 256, (c) => {
    const wash = c.createLinearGradient(0, 0, 0, 256);
    wash.addColorStop(0, "#c0c1c6");
    wash.addColorStop(0.06, "#ebe7e1");
    wash.addColorStop(0.47, "#f6f1ee");
    wash.addColorStop(0.96, "#d5d5dc");
    wash.addColorStop(1, "#999498");
    c.fillStyle = wash;
    c.fillRect(0, 0, 256, 256);
    for (let i = 0; i < 256; i++) {
      c.fillStyle = i % 7 === 1 ? "#20120c13" : "#39241907";
      c.fillRect(0, i, 256, 1);
    }
  });
  const metal = new T.MeshStandardMaterial({ color: 0x575459, map: grain, roughness: 0.65, metalness: 0.24 });
  const trim = new T.MeshStandardMaterial({ color: 0x826850, map: grain, roughness: 0.6, metalness: 0.3 });
  const gasket = new T.MeshStandardMaterial({ color: 0x262327, roughness: 0.92 });
  const glow = new T.MeshBasicMaterial({ color: 0xffc583 });
  const geo = new RoundedBoxGeometry(1, 1, 1, 1, 0.048);
  function box(
    obj: T.Object3D,
    x: number,
    y: number,
    z: number,
    w: number,
    h: number,
    d: number,
    mat: T.Material,
  ) {
    const part = new T.Mesh(geo, mat);
    part.scale.set(w, h, d);
    part.position.set(x, y, z);
    obj.add(part);
  }
  function rail(obj: T.Group, x: number, y: number, z: number, depth: number, bays: number) {
    const pitch = depth / bays;
    box(obj, x, y, z, 0.293, 0.126, depth, metal);
    box(obj, x, y + 0.057, z, 0.202, 0.031, depth - 0.023, gasket);
    for (let i = 0; i < bays; i++) {
      const center = z - depth * 0.5 + (i + 0.5) * pitch;
      box(obj, x, y + 0.079, center, 0.174, 0.042, pitch - 0.062, trim);
      box(obj, x, y + 0.098, center, 0.077, 0.011, pitch * 0.49, metal);
      box(obj, x, y + 0.071, center - pitch * 0.5, 0.327, 0.118, 0.119, metal);
      for (const side of [-1, 1]) {
        box(obj, x + side * 0.089, y + 0.132, center - pitch * 0.5, 0.042, 0.018, 0.042, gasket);
      }
    }
  }
  function clear() {
    caps.traverse((o) => {
      if (o instanceof T.InstancedMesh) o.dispose();
    });
    caps.clear();
  }
  function mount(plan: Plan) {
    clear();
    const overlap = sternIntersection(plan, plan.links);
    const used = new Set(plan.links.filter((l) => l.custom).flatMap((l) => [l.outlet, l.inlet]));
    // The starboard collar (1.1) is part of the GLB. The other sockets sit
    // on shared bulkheads. Expose their pressure dogs while unoccupied.
    for (const outlet of portsById.get(1)!) {
      const stern = outlet.key === "1.0";
      if (!stern && outlet.key !== "1.2") continue;
      if (used.has(outlet.key) || (stern ? plan.base.includes(10) : plan.hasGallery)) continue;
      const panel = new T.Group();
      panel.userData.room = 1;
      panel.userData.seal = true;
      panel.position.set(outlet.point[0], 0, -outlet.point[1]);
      panel.rotation.y = outlet.direction * Math.PI / 2;
      caps.add(panel);
      // Stay above the plasma bells. The coupling is entirely outside
      // the flight deck, sharing its centre with the unmodified port.
      const x = stern ? 0.346 : 0.105;
      box(panel, x - 0.061, 1.692, 0, 0.163, 1.066, 1.279, gasket);
      box(panel, x + 0.018, 1.692, 0, 0.049, 0.939, 1.14, trim);
      for (const s of [-1, 1]) {
        box(panel, x + 0.048, 1.692, 0.259 * s, 0.038, 0.824, 0.503, metal);
        box(panel, x + 0.073, 1.613, s * 0.119, 0.027, 0.23, 0.06, gasket);
        box(panel, x + 0.091, 1.613, s * 0.119, 0.015, 0.151, 0.018, trim);
        box(panel, x + 0.078, 1.976, s * 0.242, 0.032, 0.045, 0.294, glow);
        for (const k of [-1, 1]) {
          box(panel, x + 0.069, 1.692 + k * 0.232, s * 0.524, 0.121, 0.138, 0.212, gasket);
          box(panel, x + 0.131, 1.692 + k * 0.232, s * 0.524, 0.032, 0.078, 0.158, trim);
          box(panel, x + 0.157, 1.692 + k * 0.232, s * 0.547, 0.019, 0.044, 0.044, metal);
        }
      }
    }
    for (const r of plan.rooms) {
      if (!r.source || ![10, 13, 17].includes(r.id)) continue;
      const local = portsById.get(r.id)![0]!;
      const p = worldPort(r, local);
      // 10 shares this bulkhead with the pilot in the fixed layout. Once
      // moved to another face the same lockers need an exterior backing.
      const flushAtPilot = plan.links.some(
        (l) => l.outlet === "1.0" && l.inlet === "10.0" && l.start[0] === l.end[0],
      );
      if (r.id === 10 && !flushAtPilot) {
        const wall = new T.Group();
        wall.userData.room = r.id;
        caps.add(wall);
        wall.position.set(p.point[0], 0, -p.point[1]);
        wall.rotation.y = (p.direction * Math.PI) / 2;
        if (overlap?.inlet === local.key) {
          // Fold the locker backing into the pressure skin where the
          // bulkheads meet. Retain its width, height and room-side face.
          wall.scale.x = 0.28;
          wall.translateX(-0.065);
        }
        box(wall, -0.021, 0.846, 2.36, 0.167, 3.012, 3.21, metal);
        for (let k = 0; k < 3; k++) {
          const z = 1.299 + k * 1.053;
          box(wall, 0.058, 1.327, z, 0.074, 1.974, 1.009, trim);
          box(wall, 0.108, 1.283, z, 0.085, 1.793, 0.932, metal);
          box(wall, 0.169, 1.52, z, 0.068, 0.096, 0.67, glow);
          box(wall, 0.204, 1.53, z, 0.044, 0.179, 0.049, trim);
          box(wall, 0.084, -0.152, z, 0.151, 0.624, 0.962, metal);
          box(wall, 0.187, 0.024, z, 0.084, 0.099, 0.896, trim);
        }
        for (let i = 0; i < 4; i++) box(wall, 0.1, 0.824, 0.778 + 1.044 * i, 0.168, 2.93, 0.113, metal);
        rail(wall, 0.058, 2.352, 2.362, 3.24, 3);
      }
      if (used.has(local.key)) continue;
      const cover = new T.Group();
      cover.position.set(p.point[0], 0, -p.point[1]);
      cover.rotation.y = (p.direction * Math.PI) / 2;
      cover.userData.room = r.id;
      caps.add(cover);
      const width = r.id === 10 ? 1.47 : 1.99;
      box(cover, -0.055, 1.04, 0, 0.136, 2.655, width, metal);
      box(cover, 0.032, 1.068, 0, 0.043, 1.982, width - 0.22, trim);
      box(cover, 0.064, 1.114, 0, 0.037, 1.75, width - 0.35, metal);
      box(cover, 0.09, 1.47, 0, 0.03, 0.057, 0.53, glow);
      for (const sign of [-1, 1])
        box(cover, 0.047, 0.86, sign * (width / 2 - 0.087), 0.141, 2.901, 0.128, trim);
      box(cover, 0, -0.324, 0, 0.236, 0.571, width, metal);
      rail(cover, -0.015, 2.337, 0, width, 2);
    }
    // Cut each cap as one unit, with one instanced draw per material.
    for (const group of caps.children) {
      const batches = new Map<T.Material, T.Matrix4[]>();
      for (const child of group.children) {
        const piece = child as T.Mesh<T.BufferGeometry, T.Material>;
        piece.updateMatrix();
        const instances = batches.get(piece.material) ?? [];
        instances.push(piece.matrix);
        batches.set(piece.material, instances);
      }
      group.clear();
      for (const [material, transforms] of batches) {
        const mesh = new T.InstancedMesh(geo, material, transforms.length);
        transforms.forEach((matrix, i) => mesh.setMatrixAt(i, matrix));
        group.add(mesh);
      }
    }
  }
  return {
    mount,
    cut(sight: readonly T.Vector2[], opening: number) {
      for (const obj of caps.children) {
        const eye = sight[obj.userData.room]!;
        const a = obj.rotation.y;
        const facing = eye.x * Math.cos(a) - eye.y * Math.sin(a);
        const k = opening * T.MathUtils.smoothstep(facing, -0.095, 0.225);
        if (obj.userData.seal) {
          const portion = 1 - T.MathUtils.smoothstep(k, 0.24, 0.615);
          obj.scale.y = portion;
          obj.position.y = 1.158 * (1 - portion);
          obj.visible = portion > 0.001;
          continue;
        }
        obj.scale.y = 1 - 0.64 * k;
        obj.position.y = -0.35 * k;
      }
    },
    dispose() {
      clear();
      grain.dispose();
      gasket.dispose();
      geo.dispose();
      metal.dispose();
      trim.dispose();
      glow.dispose();
      caps.removeFromParent();
    },
  };
}

// The original pair is moved when its aft port is occupied. No shell or
// auxiliary hull is inserted underneath the selected rooms.
export function endDrives(parent: T.Group) {
  const mount = new T.Group();
  parent.add(mount);
  const finish = [0x232730, 0x514e50, 0x966643].map(
    (color) => new T.MeshStandardMaterial({ color, metalness: 0.43, roughness: 0.5 }),
  );
  const glow = new T.MeshBasicMaterial({ color: 0x91ddff });
  const rings = [
    [0, 0.407],
    [0.052, 0.465],
    [0.139, 0.48],
    [0.22, 0.471],
    [0.31, 0.457],
    [0.66, 0.478],
    [0.944, 0.46],
    [1.24, 0.477],
    [1.53, 0.54],
    [1.648, 0.482],
    [1.649, 0.054],
    [0.357, 0.126],
    [0.26, 0.251],
    [0.15, 0.321],
    [0.05, 0.379],
    [0, 0.407],
  ];
  const casing = new T.LatheGeometry(
    rings.map(([x, r]) => new T.Vector2(r!, x!)),
    32,
  ).rotateZ(-Math.PI / 2);
  const collar = new T.CylinderGeometry(1, 1, 1, 32).rotateZ(-Math.PI / 2);
  const lip = new T.TorusGeometry(1, 0.044, 6, 32).rotateY(Math.PI / 2);
  const strut = new RoundedBoxGeometry(1, 1, 1, 1, 0.068);
  const nozzles = [-1, 1].map(() => {
    const g = new T.Group();
    mount.add(g);
    g.add(new T.Mesh(casing, finish[0]));
    const emitter = new T.Mesh(collar, glow);
    emitter.scale.set(0.035, 0.275, 0.275);
    emitter.position.x = 0.252;
    g.add(emitter);
    for (const x of [0.067, 0.226, 0.358, 0.757, 1.104, 1.301]) {
      const edge = new T.Mesh(lip, finish[x === 0.757 ? 2 : 1]);
      edge.position.x = x;
      edge.scale.setScalar(x < 0.35 ? 0.47 : x > 1.2 ? 0.502 : 0.483);
      g.add(edge);
    }
    // Longitudinal heat sinks sit outside the nozzle; nothing crosses the bore.
    const fins = new T.InstancedMesh(strut, finish[1], 16);
    const transform = new T.Matrix4();
    const scale = new T.Vector3(0.319, 0.038, 0.072);
    for (let i = 0; i < fins.count; i++) {
      const a = i * Math.PI / 8;
      transform.makeRotationX(a).scale(scale);
      transform.setPosition(0.526, 0.471 * Math.cos(a), 0.471 * Math.sin(a));
      fins.setMatrixAt(i, transform);
    }
    g.add(fins);
    const bracket = new T.Mesh(strut, finish[0]);
    bracket.scale.set(0.326, 1.178, 1.144);
    bracket.position.x = 1.457;
    g.add(bracket);
    return g;
  });
  return {
    power(started: boolean) {
      glow.color.setHex(started ? 0x91ddff : 0x263342);
    },
    set(ports: readonly { x: number; y: number; z: number }[]) {
      mount.visible = ports.length === 2;
      ports.forEach(({ x, y, z }, i) => nozzles[i]?.position.set(x, z, -y));
    },
    dispose() {
      for (const group of nozzles) {
        for (const part of group.children) if (part instanceof T.InstancedMesh) part.dispose();
      }
      for (const item of [casing, collar, lip, strut, glow, ...finish]) item.dispose();
      mount.removeFromParent();
    },
  };
}
