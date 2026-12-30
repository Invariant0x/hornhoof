import * as T from "three";
import { relocate } from "../docking";
import type { Plan } from "../plan";

type Lamp = {
  id: number;
  gate: number;
  x: number;
  y: number;
  z: number;
  azimuth: number;
  length: number;
  top: boolean;
};

// Derive luminous strips from the actual emissive geometry. One instanced
// draw covers all installed hulls, without blurring the cockpit or the sky.
export function hullLights(parent: T.Group) {
  const lamps = new Map<string, Lamp>();
  function register(mesh: T.Mesh<T.BufferGeometry>) {
    const geom = mesh.geometry;
    const index = geom.getIndex();
    if (!index) return;
    const color = geom.getAttribute("color");
    const pos = geom.getAttribute("position");
    const normal = geom.getAttribute("normal");
    const p = new T.Vector3();
    const box = new T.Box3();
    for (let i = 0; i < index.count; i += 3) {
      const first = index.getX(i);
      const kind = Math.round(255 * color.getZ(first));
      if ((kind & 15) !== 6 || kind < 16) continue;
      const section = kind >> 4;
      const top = section === 15;
      const azimuth = ((section - 1) * Math.PI) / 4;
      p.fromBufferAttribute(normal, first).transformDirection(mesh.matrixWorld);
      if ((top ? p.y : p.x * Math.cos(azimuth) - p.z * Math.sin(azimuth)) < 0.91) continue;
      box.makeEmpty();
      for (let j = i; j < i + 3; j++) {
        p.fromBufferAttribute(pos, index.getX(j)).applyMatrix4(mesh.matrixWorld);
        box.expandByPoint(p);
      }
      const w = box.max.x - box.min.x;
      const d = box.max.z - box.min.z;
      const span = Math.hypot(w, d);
      box.getCenter(p);
      if (top ? p.y < 2.72 || Math.min(w, d) < 0.077 : p.y < 1.44 || p.y > 1.79 || span < 0.28) continue;
      const id = Math.round(255 * color.getX(first));
      const gate = Math.round(255 * color.getY(first));
      const key = [id, gate, Math.round(4 * p.x), Math.round(4 * p.y), Math.round(4 * p.z)].join("/");
      if ((lamps.get(key)?.length ?? 0) >= span) continue;
      lamps.set(key, { id, gate, x: p.x, y: -p.z, z: p.y, azimuth, length: span, top });
    }
  }

  const plane = new T.PlaneGeometry(1, 1);
  const geometry = new T.InstancedBufferGeometry();
  geometry.index = plane.index;
  geometry.setAttribute("position", plane.getAttribute("position"));
  const material = new T.ShaderMaterial({
    transparent: true,
    blending: T.AdditiveBlending,
    depthWrite: false,
    uniforms: { strength: { value: 1 } },
    vertexShader: `
      attribute vec4 lamp,orientation;
      varying vec2 q;
      varying float extent;
      varying vec3 tint;
      void main(){
        vec4 mv=modelViewMatrix*vec4(lamp.xyz,1.);
        vec3 n=normalMatrix*orientation.xyz;
        float k=smoothstep(.0,.37,dot(normalize(-mv.xyz),n));
        float top=orientation.y;
        extent=lamp.w*.5;
        q=position.xy*vec2(2.*extent+1.38,1.24);
        // A face-aligned halo cannot slice through the window at an
        // oblique view, as a flat camera-facing particle would.
        vec3 u=vec3(orientation.z+top,0.,-orientation.x);
        vec3 v=vec3(0.,1.-top,-top);
        mv=modelViewMatrix*vec4(lamp.xyz+q.x*u+q.y*v,1.);
        tint=k*mix(vec3(1.,.486,.179),vec3(.31,.78,1.),orientation.w);
        gl_Position=projectionMatrix*mv;
      }
    `,
    fragmentShader: `
      uniform float strength;
      varying vec2 q;
      varying float extent;
      varying vec3 tint;
      void main(){
        float d=length(vec2(max(0.,abs(q.x)-extent),q.y));
        float power=.197*exp(-8.8*d)+.083*max(0.,exp(-5.*d)-.051);
        gl_FragColor=vec4(tint,power*strength);
      }
    `,
  });
  geometry.instanceCount = 0;
  const glow = new T.Mesh(geometry, material);
  glow.frustumCulled = false;
  parent.add(glow);
  function mount(plan: Plan, visible: (id: number, gate: number) => boolean, doors: readonly T.Vector4[]) {
    const size = lamps.size;
    let lamp = geometry.getAttribute("lamp") as T.InstancedBufferAttribute | undefined;
    let direction = geometry.getAttribute("orientation") as T.InstancedBufferAttribute | undefined;
    if (!lamp || !direction || lamp.count < size) {
      geometry.dispose();
      lamp = new T.InstancedBufferAttribute(new Float32Array(size * 4), 4);
      direction = new T.InstancedBufferAttribute(new Float32Array(size * 4), 4);
      geometry.setAttribute("lamp", lamp);
      geometry.setAttribute("orientation", direction);
    }
    let n = 0;
    for (const light of lamps.values()) {
      const { id, gate, x, y, z, azimuth, length, top } = light;
      if (!visible(id, gate)) continue;
      const room = plan.rooms.find((r) => r.id === id);
      if (!room || !plan.ids.includes(id)) continue;
      if (!top && doors.slice(id * 4, id * 4 + 4).some((r) => Math.abs(x - r.x) < r.z && Math.abs(y + r.y) < r.w)) continue;
      const point = relocate(room, [x, y]);
      const a = azimuth + ((room.turn ?? 0) * Math.PI) / 2;
      const dx = top ? 0 : Math.cos(a);
      const dz = top ? 0 : -Math.sin(a);
      lamp.setXYZW(n, point[0] + dx * 0.058, z + (top ? 0.025 : 0), -point[1] + dz * 0.058, top ? 0 : length);
      direction.setXYZW(n++, dx, Number(top), dz, Number(top && x > (room.source?.x ?? room.x)));
    }
    geometry.instanceCount = n;
    lamp.needsUpdate = direction.needsUpdate = true;
  }
  function cut(opening: number) {
    glow.visible = opening < 0.9 && geometry.instanceCount > 0;
    material.uniforms.strength!.value = 1 - T.MathUtils.smoothstep(opening, 0, 0.88);
  }
  return { register, mount, cut };
}
