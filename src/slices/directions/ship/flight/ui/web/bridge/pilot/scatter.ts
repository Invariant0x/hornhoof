import * as T from "three";

// Diffraction only at known light apertures. One depth-tested, instanced draw
// for the entire fixture bank, with physical radii instead of screen pixels.
type Source = readonly [number, number, number, number, number];
export function scatter(root: T.Object3D, sources: readonly Source[]) {
  const geometry = new T.InstancedBufferGeometry();
  geometry.setAttribute("position", new T.Float32BufferAttribute([-1,-1,0, 1,-1,0, 1,1,0, -1,1,0], 3));
  geometry.setIndex([0,1,2, 0,2,3]);
  geometry.setAttribute("aperture", new T.InstancedBufferAttribute(
    new Float32Array(sources.flatMap(([x,y,z,r]) => [x,y,z,r])), 4));
  geometry.setAttribute("tint", new T.InstancedBufferAttribute(
    new Float32Array(sources.flatMap(s => new T.Color(s[4]).toArray())), 3));
  geometry.instanceCount = sources.length;
  const gain = { value: 1 };
  const material = new T.ShaderMaterial({
    transparent: true, depthWrite: false, blending: T.AdditiveBlending, toneMapped: false,
    uniforms: { gain },
    vertexShader: `
      attribute vec4 aperture;
      attribute vec3 tint;
      varying vec2 local;
      varying vec3 radiance;
      void main(){
        vec4 lens = modelViewMatrix * vec4(aperture.xyz, 1.);
        lens.xyz -= normalize(lens.xyz) * .035;
        lens.xy += position.xy * aperture.w;
        gl_Position = projectionMatrix * lens;
        local = position.xy;
        radiance = tint;
      }`,
    fragmentShader: `
      uniform float gain;
      varying vec2 local;
      varying vec3 radiance;
      void main(){
        float d = dot(local, local);
        float scatter = .26 * exp(-d * 54.) + .093 * exp(-d * 8.);
        gl_FragColor = vec4(radiance, gain * scatter);
      }`,
  });
  const field = new T.Mesh(geometry, material);
  field.frustumCulled = false;
  root.add(field);
  return {
    set(strength: number) {
      gain.value = strength;
      field.visible = strength > .003;
    },
    dispose() {
      field.removeFromParent();
      material.dispose();
      geometry.dispose();
    },
  };
}
