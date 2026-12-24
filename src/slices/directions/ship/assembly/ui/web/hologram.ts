import * as T from "three";
import type { Layout } from "./layout";

// The volume stays translucent even when the near wall of the ship hides
// the landing. A subtle one-metre floor grid makes the distance legible.
export function hologram(root: T.Group) {
  const geo = new T.BufferGeometry();
  const coords = new T.BufferAttribute(new Float32Array(3 * 3 * 64), 3);
  geo.setAttribute("position", coords);
  const material = new T.ShaderMaterial({
    transparent: true,
    depthTest: false,
    depthWrite: false,
    side: T.DoubleSide,
    uniforms: { tint: { value: new T.Color() } },
    vertexShader: `
    varying vec3 local;
    void main(){
      local=position;
      gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);
    }`,
    fragmentShader: `
    varying vec3 local;
    uniform vec3 tint;
    void main(){
      vec2 d=abs(fract(local.xz+.5)-.5)/max(vec2(.0001),fwidth(local.xz));
      float line=1.-min(min(d.x,d.y),1.);
      float opacity=local.y<.03?.156+line*.257:.045+.048*local.y;
      gl_FragColor=vec4(tint,opacity);
      #include <colorspace_fragment>
    }`,
  });
  const surface = new T.Mesh(geo, material);
  surface.frustumCulled = false;
  surface.renderOrder = 3;
  surface.visible = false;
  root.add(surface);
  return {
    set(plan: Layout | undefined, invalid: boolean) {
      if (!plan) {
        surface.visible = false;
        return;
      }
      let v = 0;
      const at = (point: T.Vector3, y = 0) => coords.setXYZ(v++, point.x, y, point.z);
      for (const { a, b } of plan.rim.spans) {
        if (a.distanceToSquared(b) < 0.00001) continue;
        coords.setXYZ(v++, 0, 0, 0);
        at(a);
        at(b);
        at(a);
        at(b);
        at(a, 1.01);
        at(a, 1.01);
        at(b);
        at(b, 1.01);
      }
      for (const { rails } of plan.doors) {
        if (rails.length !== 2) continue;
        const [a, b] = rails;
        at(a!.a);
        at(a!.b);
        at(b!.a);
        at(b!.a);
        at(a!.b);
        at(b!.b);
      }
      coords.needsUpdate = true;
      geo.setDrawRange(0, v);
      material.uniforms.tint!.value.setHex(invalid ? 0xff7356 : 0x61cdf1);
      surface.visible = true;
    },
    dispose() {
      geo.dispose();
      surface.removeFromParent();
      material.dispose();
    },
  };
}
