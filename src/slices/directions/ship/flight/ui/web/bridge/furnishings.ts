import * as T from "three";
import type { Furnishing, FurnitureMove } from "@contract";
import inventory from "../assets/models/furniture.json";
import { normals, relocate, rotated } from "./docking";
import type { Plan, Room } from "./plan";

const pieces = inventory.entries as Furnishing[];

// Only the source mesh owns the vertices. Move its pivot into the target
// room's original frame; the room's own pose is applied once in the shader.
export function pose(move: FurnitureMove) {
  const [x, y] = rotated(move.source.pivot, move.turn);
  return [move.room, move.turn, move.x - x, -(move.y - y)] as const;
}

export function sameLayout(a: Plan["furniture"], b: Plan["furniture"]) {
  if (a === b) return true;
  if (!a || !b) return !a?.length && !b?.length;
  if (a.length !== b.length) return false;
  return a.every((m, i) => {
    const n = b[i]!;
    return (
      m.code === n.code && m.room === n.room && m.x === n.x && m.y === n.y &&
      m.turn === n.turn && m.hidden === n.hidden
    );
  });
}

// One small data texture and one instanced contact pass per ship. The
// assembly never creates a material, mesh or render target per item.
export function furnishings(parent: T.Group) {
  const rows = new Float32Array(64 * 4);
  const transforms = new T.DataTexture(rows, 64, 1, T.RGBAFormat, T.FloatType);
  transforms.needsUpdate = true;
  const geometry = new T.PlaneGeometry(1, 1);
  geometry.rotateX(-Math.PI / 2);
  const material = new T.ShaderMaterial({
    depthWrite: false,
    transparent: true,
    vertexShader: `
      varying vec2 local;
      void main(){
        local=uv*2.-1.;
        gl_Position=projectionMatrix*modelViewMatrix*instanceMatrix*vec4(position,1.);
      }
    `,
    fragmentShader: `
      varying vec2 local;
      void main(){
        vec2 edge=max(abs(local)-.43,0.);
        float shadow=1.-smoothstep(.0,.55,length(edge));
        gl_FragColor=vec4(.012,.008,.015,shadow*.47);
      }
    `,
  });
  const contacts = new T.InstancedMesh(geometry, material, pieces.length);
  contacts.count = 0;
  contacts.frustumCulled = false;
  parent.add(contacts);

  const selected = new Map<number, FurnitureMove>();
  const views: Room[] = [];
  function mount(plan: Plan) {
    selected.clear();
    views.length = 0;
    rows.fill(0);
    for (const m of plan.furniture ?? []) {
      if (m.code !== m.source.code || m.code < 1 || m.code > 63 || !normals[m.turn]) continue;
      selected.set(m.code, m);
      if (m.hidden) continue;
      rows.set(pose(m), 4 * m.code);
      const dest = plan.rooms.find((r) => r.id === m.room);
      if (dest && m.source.room !== dest.id && plan.ids.includes(dest.id))
        views.push({ ...dest, id: m.source.room });
    }
    transforms.needsUpdate = true;
    const matrix = new T.Matrix4();
    const scale = new T.Vector3();
    contacts.count = 0;
    for (const item of pieces) {
      const change = selected.get(item.code);
      if (change?.hidden || (item.gate === 140 && plan.ids.includes(12))) continue;
      const id = change?.room ?? item.room;
      if (!plan.ids.includes(id)) continue;
      const room = plan.rooms.find((r) => r.id === id)!;
      const [a, b, c, d] = item.bounds;
      const [px, py] = item.pivot;
      const turn = change?.turn ?? 0;
      const [dx, dy] = rotated([(a + c) * 0.5 - px, (b + d) * 0.5 - py], turn);
      const [x, y] = relocate(room, [(change?.x ?? px) + dx, (change?.y ?? py) + dy]);
      const h = id === 1 || id === 10 || id === 13 || id === 17 ? 0.045 : 0.037;
      matrix.makeRotationY((turn + (room.turn ?? 0)) * Math.PI * 0.5);
      matrix.scale(scale.set(c - a + 0.24, 1, d - b + 0.24)).setPosition(x, h, -y);
      contacts.setMatrixAt(contacts.count++, matrix);
    }
    contacts.instanceMatrix.needsUpdate = true;
  }
  function visible(plan: Plan, check: (owner: number, gate: number) => boolean) {
    return (owner: number, gate: number, code: number) => {
      const item = code < 64 && selected.get(code);
      if (!item) return check(owner, gate);
      return !item.hidden && plan.ids.includes(item.room) && !(gate === 140 && plan.ids.includes(12));
    };
  }
  function dispose() {
    transforms.dispose();
    contacts.removeFromParent();
    contacts.dispose();
    geometry.dispose();
    material.dispose();
  }
  return { transforms, views, mount, visible, dispose };
}
