import * as T from "three";
import { NEBULA_STEPS, smoothstep, splitmix32, type NebulaSample } from "./types";

// One periodic density texture (108 KiB), shared by all sectors. Interpolate
// the coarse lattice before upload so each ray step needs a single lookup.
function densityTexture() {
  const side = 48;
  const voxels = new Uint8Array(side ** 3);
  const random = splitmix32(0x851cab);
  for (const [cells, weight] of [[4, 134], [8, 70], [16, 36], [32, 15]] as const) {
    const grid = Float32Array.from({ length: cells ** 3 }, random);
    const axis = Array.from({ length: side }, (_, i) => {
      const p = cells * i / side;
      const low = Math.floor(p);
      return { low, high: (low + 1) % cells, blend: smoothstep(0, 1, p - low) };
    });
    const mix = T.MathUtils.lerp;
    const row = (k: number, j: number) => cells * (k * cells + j);
    const line = (i: number, x: (typeof axis)[number]) => mix(grid[i + x.low]!, grid[i + x.high]!, x.blend);
    let offset = 0;
    for (const z of axis) {
      for (const y of axis) {
        const a = row(z.low, y.low), b = row(z.low, y.high);
        const c = row(z.high, y.low), d = row(z.high, y.high);
        for (const x of axis) {
          const sample = mix(mix(line(a, x), line(b, x), y.blend), mix(line(c, x), line(d, x), y.blend), z.blend);
          voxels[offset] = voxels[offset]! + Math.round(weight * sample);
          offset++;
        }
      }
    }
  }
  const tex = new T.Data3DTexture(voxels, side, side, side);
  tex.format = T.RedFormat;
  tex.minFilter = tex.magFilter = T.LinearFilter;
  tex.wrapS = tex.wrapT = tex.wrapR = T.RepeatWrapping;
  tex.needsUpdate = true;
  return tex;
}

// All distances are measured along one world-space ray. The camera only
// selects the ray. Near wisps and the distant ridge keep their relative depth.
export const nebulaShader = `
  uniform highp sampler3D cloudDensity;
  uniform sampler2D filaments;
  uniform vec3 cloudTint;
  uniform vec4 cloudPath[${NEBULA_STEPS}], cloudLayer[${NEBULA_STEPS}];
  vec3 crossCloud(vec3 background, vec3 ray) {
    // The bright filaments belong to the far wall. Up close their contrast
    // fades; only the diffuse, low-density volume surrounds the observer.
    vec3 center = cloudPath[${Math.floor(NEBULA_STEPS / 2)}].xyz;
    float edge = 1. - smoothstep(.3, .94, uNebulaIntensity);
    float along = dot(center, ray);
    vec3 nearRay = ray * max(0., along) - center;
    float impact = dot(nearRay, nearRay);
    float rim = edge * uNebulaIntensity * smoothstep(-.09, .24, along) * (1. - smoothstep(.22, .88, impact));
    vec3 glow = vec3(0.);
    float transmission = 1.;
    for (int i = 0; i < ${NEBULA_STEPS}; ++i) {
      vec4 layer = cloudLayer[i];
      vec3 p = ray * cloudPath[i].w - cloudPath[i].xyz;
      p.yz = mat2(layer.x, layer.y, -layer.y, layer.x) * p.yz;
      vec3 q = p * vec3(.85, 1.48, 1.15);
      float envelope = 1. - smoothstep(.02, .95, dot(q, q));
      float gas = texture(cloudDensity, q * .83 + vec3(.47,.39,.74)).r;
      float knots = smoothstep(.36, .76, gas);
      float opacity = envelope * layer.z * (.006 + .079 * knots);
      vec3 hue = mix(uNebulaColor, cloudTint, clamp(layer.w + .66 - gas, 0., 1.));
      glow += transmission * opacity * hue * (.03 + (.07 + .31 * edge) * knots * knots);
      transmission *= 1. - opacity;
    }
    // The observer moves inside a distant shell. The ray/sphere intersection
    // gives depth-dependent parallax without stretching the map into a plane.
    float farSide = along + sqrt(max(0., 1. - dot(center, center) + along * along));
    vec3 wall = ray * farSide - center;
    vec3 veil = sphereLight(filaments, normalize(vec3(
      dot(wall, vec3(.66,.0,.75)), wall.y, dot(wall, vec3(.75,.0,-.66)))));
    float luminous = max(veil.b, veil.r);
    vec3 gasLight = mix(cloudTint, uNebulaColor, smoothstep(.17, .94, veil.r / (.018 + luminous)));
    glow += rim * luminous * gasLight * (.58 + 1.65 * luminous);
    transmission *= 1. - rim * smoothstep(.025, .4, luminous) * .57;
    return background * transmission + glow;
  }
`;

export function nebulaVolume(filaments: T.Texture) {
  filaments.colorSpace = T.SRGBColorSpace;
  filaments.wrapS = T.RepeatWrapping;
  const cloudDensity = densityTexture();
  const cloudTint = new T.Color();
  const path = Array.from({ length: NEBULA_STEPS }, () => new T.Vector4());
  const layers = path.map(() => new T.Vector4());
  return {
    uniforms: {
      cloudDensity: { value: cloudDensity },
      filaments: { value: filaments },
      cloudTint: { value: cloudTint },
      cloudPath: { value: path },
      cloudLayer: { value: layers },
    },
    update(sample: NebulaSample) {
      cloudTint.set(sample.secondaryColor);
      for (let i = 0; i < sample.layers.length; i++) {
        const { position, depthWeight, size, rotation, opacity, tintMix } = sample.layers[i]!;
        path[i]!.set(position[0] / size, position[1] / size, position[2] / size, depthWeight);
        layers[i]!.set(Math.cos(rotation), Math.sin(rotation), opacity, tintMix);
      }
    },
    dispose() {
      cloudDensity.dispose();
      filaments.dispose();
    },
  };
}
