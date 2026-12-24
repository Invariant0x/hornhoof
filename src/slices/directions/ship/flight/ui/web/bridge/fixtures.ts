import * as T from "three";
import { relocate } from "./docking";
import type { Plan } from "./plan";

// All cabin and interlock lights share one draw. Their locations are fixed
// in the hull, so looking behind a bulkhead occludes the bulbs naturally.
export function fixtures(parent: T.Group) {
  const plane = new T.PlaneGeometry(1, 1);
  const geo = new T.InstancedBufferGeometry();
  geo.index = plane.index;
  geo.setAttribute("position", plane.attributes.position!);
  const points = new T.InstancedBufferAttribute(new Float32Array(80 * 4), 4);
  const tint = new T.InstancedBufferAttribute(new Float32Array(80 * 4), 4);
  geo.setAttribute("source", points);
  geo.setAttribute("tint", tint);
  const material = new T.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    blending: T.AdditiveBlending,
    uniforms: { clock: { value: 0 } },
    vertexShader: `
      attribute vec4 source,tint;
      varying vec2 pos;
      varying vec4 light;
      uniform float clock;
      void main(){
        vec4 mv=modelViewMatrix*vec4(source.xyz,1.);
        pos=position.xy*2.;
        mv.xy+=position.xy*source.w;
        gl_Position=projectionMatrix*mv;
        light=vec4(tint.rgb,tint.a*(.96+.04*cos(clock*2.4+source.z)));
      }
    `,
    fragmentShader: `
      varying vec2 pos;
      varying vec4 light;
      void main(){
        float r=length(pos);
        float a=max(0.,exp(-6.2*r)-.0021);
        gl_FragColor=vec4(light.rgb,a*light.a);
      }
    `,
  });
  const mesh = new T.Mesh(geo, material);
  mesh.frustumCulled = false;
  parent.add(mesh);
  function install(plan: Plan) {
    let n = 0,
      owner = 0;
    const ids = new Set(plan.ids);
    function put(x: number, y: number, z: number, size = 1.41, alpha = 0.47, color = 0xffac4c) {
      if (owner) {
        const r = plan.rooms.find((r) => r.id === owner)!;
        const pos = relocate(r, [x, -z]);
        x = pos[0];
        z = -pos[1];
      }
      points.setXYZW(n, x, y, z, size);
      const c = new T.Color(color);
      tint.setXYZW(n++, c.r, c.g, c.b, alpha);
    }
    put(4, 1.483, 0.746);
    put(6.447, 2.121, 0.459);
    if (plan.hasGallery) put(0.878, 1.852, 1.511);
    owner = 10;
    if (ids.has(10)) {
      put(-6.533, 2.201, 1.044);
      put(-4.16, 2.201, 1.044);
      put(-2.82, 1.758, 0.452);
      put(-2.365, 1.423, 3.479);
    }
    owner = 17;
    if (ids.has(17)) {
      put(0.16, 1.855, -4.335);
      put(-3.407, 2.09, -8.79);
      put(-1.347, 2.083, -8.411);
      put(-4.698, 1.363, -6.407, 2.52, 0.34, 0xff7a1f);
    }
    owner = 13;
    if (ids.has(13)) {
      for (const z of [-5.37, -6.23])
        for (const x of [4.525, 6.63]) put(x, z < -6 ? 1.946 : 1.632, z, 2.16, 0.26, 0xffef8a);
    }
    owner = 3;
    if (ids.has(3)) put(-16.45, 1.946, -1.92, 5.037, 0.58, 0x67ecff);
    owner = 0;
    for (const link of plan.links) {
      if (link.builtIn || link.custom) continue;
      put((link.start[0] + link.end[0]) * 0.5, 1.86, -(link.start[1] + link.end[1]) * 0.5, 1.55, 0.47);
    }
    geo.instanceCount = n;
    points.needsUpdate = tint.needsUpdate = true;
  }
  return {
    install,
    advance(time: number) {
      material.uniforms.clock!.value = time;
    },
  };
}
