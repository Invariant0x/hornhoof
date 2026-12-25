// Procedural GLSL materials for rocks (3D Voronoi fractures, edge catch), planets and rings.

import * as T from "three";
import type { RockKind } from "./types";

export const SUN_DIR = new T.Vector3(0.92, 0.22, -0.32).normalize();

type RockPalette = Readonly<{
  base: string;
  ridge: string;
  vein: string;
  crack: string;
  metalness: number;
  veinMode: number;
  bump: number;
}>;

const ROCK_PALETTE: Record<RockKind, RockPalette> = {
  basalt: { base: "#181c22", ridge: "#767a80", vein: "#4c5056", crack: "#0c0f14", metalness: 0.08, veinMode: 0, bump: 0.48 },
  metallic: { base: "#20252d", ridge: "#8c8172", vein: "#b89a72", crack: "#0f1318", metalness: 0.84, veinMode: 1, bump: 0.4 },
  ochre: { base: "#472b1b", ridge: "#c48e5a", vein: "#8d5735", crack: "#22130c", metalness: 0.1, veinMode: 3, bump: 0.52 },
  "ice-veined": { base: "#151b23", ridge: "#566877", vein: "#bce6f6", crack: "#0c1117", metalness: 0.34, veinMode: 2, bump: 0.45 },
};

const ROCK_VERT = `
  attribute float ao;
  attribute float edge;
  varying vec3 vNormalW, vPosW, vLocal;
  varying float vAo, vEdge;
  varying mat3 vRotMat;
  void main() {
    vec4 worldPos = modelMatrix * vec4(position, 1.0);
    vPosW = worldPos.xyz;
    vLocal = position;
    vRotMat = mat3(normalize(modelMatrix[0].xyz), normalize(modelMatrix[1].xyz), normalize(modelMatrix[2].xyz));
    vNormalW = normalize(vRotMat * normal);
    vAo = ao;
    vEdge = edge;
    gl_Position = projectionMatrix * viewMatrix * worldPos;
  }
`;

const ROCK_FRAG = `
  uniform vec3 uBase, uRidge, uVein, uCrack, uSunDir, uNebulaColor;
  uniform float uMetal, uVeinMode, uBump, uNebulaIntensity, uRockOpacity;
  varying vec3 vNormalW, vPosW, vLocal;
  varying float vAo, vEdge;
  varying mat3 vRotMat;
  float hash13(vec3 p) { return fract(sin(dot(p, vec3(127.1, 311.7, 74.7))) * 43758.5453); }
  float grain(vec3 p) {
    vec3 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(
      mix(mix(hash13(i), hash13(i + vec3(1,0,0)), f.x), mix(hash13(i + vec3(0,1,0)), hash13(i + vec3(1,1,0)), f.x), f.y),
      mix(mix(hash13(i + vec3(0,0,1)), hash13(i + vec3(1,0,1)), f.x), mix(hash13(i + vec3(0,1,1)), hash13(i + vec3(1,1,1)), f.x), f.y),
      f.z
    );
  }
  float ridged(vec3 p) {
    float r = 1.0 - abs(grain(p) * 2.0 - 1.0);
    return r * r;
  }
  float rockDetail(vec3 p) {
    return ridged(p * 1.45) * 0.54 + grain(p * 5.2) * 0.30 + grain(p * 12.5) * 0.16;
  }
  void main() {
    vec3 q = vLocal * 2.1 + vec3(grain(vLocal * 1.8 + 1.3), grain(vLocal * 1.8 + 5.7), grain(vLocal * 1.8 + 9.1)) * 0.62;
    float eps = 0.028;
    float h0 = rockDetail(q);
    vec3 gradL = vec3(
      rockDetail(q + vec3(eps, 0.0, 0.0)) - h0,
      rockDetail(q + vec3(0.0, eps, 0.0)) - h0,
      rockDetail(q + vec3(0.0, 0.0, eps)) - h0
    ) / eps;
    vec3 nBase = normalize(vNormalW);
    vec3 gradW = vRotMat * gradL;
    vec3 projGrad = gradW - nBase * dot(gradW, nBase);
    float gMag = length(projGrad);
    vec3 gClamped = gMag > 1.8 ? projGrad * (1.8 / gMag) : projGrad;
    vec3 N = normalize(nBase - gClamped * (uBump * 0.24));
    vec3 V = normalize(cameraPosition - vPosW);

    float crevice = (1.0 - smoothstep(0.16, 0.40, h0)) * (1.0 - vEdge * 0.65);
    vec3 albedo = mix(uBase, uVein, smoothstep(0.28, 0.78, h0 * 0.76 + vAo * 0.28));
    float metallicPatch = 0.0, iceVein = 0.0;
    if (uVeinMode < 0.5) {
      albedo = mix(albedo, uRidge, clamp(vEdge * 0.54, 0.0, 1.0));
      albedo = mix(albedo, uCrack, crevice * 0.44);
    } else if (uVeinMode < 1.5) {
      metallicPatch = smoothstep(0.50, 0.80, grain(q * 1.4)) * 0.72 + vEdge * 0.36;
      albedo = mix(uBase, uVein, clamp(metallicPatch * 0.70, 0.0, 1.0));
      albedo = mix(albedo, uCrack, crevice * 0.38);
    } else if (uVeinMode < 2.5) {
      float regMask = smoothstep(0.60, 0.82, grain(vLocal * 1.7 + 3.1));
      iceVein = smoothstep(0.74, 0.94, ridged(q * 2.0)) * regMask;
      albedo = mix(uBase, vec3(0.27, 0.33, 0.38), smoothstep(0.30, 0.78, h0));
      albedo = mix(albedo, uCrack, crevice * 0.42);
      albedo = mix(albedo, uVein, iceVein * 0.48);
    } else {
      albedo = mix(uBase, uVein, smoothstep(0.28, 0.76, grain(q * 1.5)) * 0.74);
      albedo = mix(albedo, uRidge, clamp(vEdge * 0.52, 0.0, 1.0));
      albedo = mix(albedo, uCrack, crevice * 0.48);
    }

    float ndl = dot(N, uSunDir);
    float diff = max(ndl, 0.0), terminator = smoothstep(-0.14, 0.36, ndl), sunVis = smoothstep(-0.12, 0.65, ndl);
    float specPow = uVeinMode > 0.5 && uVeinMode < 1.5 ? 36.0 : mix(18.0, 42.0, iceVein);
    float specStrength = uVeinMode > 0.5 && uVeinMode < 1.5 ? 0.22 + metallicPatch * 0.12 : 0.04 + uMetal * 0.16 + iceVein * 0.2;
    float spec = pow(max(dot(N, normalize(uSunDir + V)), 0.0), specPow) * specStrength * terminator;
    vec3 specCol = mix(vec3(1.0, 0.89, 0.74), vec3(0.78, 0.90, 0.98), iceVein);
    float fresnel = pow(1.0 - max(dot(N, V), 0.0), 3.3) * sunVis;
    vec3 edgeCatch = vec3(1.0, 0.88, 0.72) * (vEdge * terminator * 0.24 + fresnel * 0.28);
    vec3 sunLight = vec3(1.0, 0.87, 0.70) * (diff * 1.24 + terminator * 0.12);
    vec3 ambient = vec3(0.022, 0.029, 0.042) + uNebulaColor * (uNebulaIntensity * 0.16);
    vec3 nebRim = uNebulaColor * pow(1.0 - max(dot(N, V), 0.0), 3.4) * (uNebulaIntensity * 0.38);
    vec3 color = albedo * (ambient + sunLight) * (0.44 + 0.56 * vAo) + specCol * spec + edgeCatch + nebRim + uVein * iceVein * (terminator * 0.06);
    gl_FragColor = vec4(color, uRockOpacity);
    #include <colorspace_fragment>
  }
`;

const PLANET_VERT = `
  varying vec3 vNormalW, vPosW, vLocal;
  void main() {
    vec4 worldPos = modelMatrix * vec4(position, 1.0);
    vPosW = worldPos.xyz;
    vLocal = position;
    vNormalW = normalize(mat3(modelMatrix) * normal);
    gl_Position = projectionMatrix * viewMatrix * worldPos;
  }
`;

const PLANET_FRAG = `
  uniform vec3 uColorA, uColorB, uAtmo, uSunDir;
  uniform float uOpacity;
  varying vec3 vNormalW, vPosW, vLocal;
  float hash(vec3 p) { return fract(sin(dot(p, vec3(127.1, 311.7, 74.7))) * 43758.5453); }
  float n3(vec3 p) {
    vec3 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(
      mix(mix(hash(i), hash(i + vec3(1,0,0)), f.x), mix(hash(i + vec3(0,1,0)), hash(i + vec3(1,1,0)), f.x), f.y),
      mix(mix(hash(i + vec3(0,0,1)), hash(i + vec3(1,0,1)), f.x), mix(hash(i + vec3(0,1,1)), hash(i + vec3(1,1,1)), f.x), f.y),
      f.z
    );
  }
  void main() {
    vec3 N = normalize(vNormalW), V = normalize(cameraPosition - vPosW);
    float band = 0.5 + 0.5 * sin(vLocal.y * 11.0 + n3(vLocal * 3.8) * 3.4);
    vec3 surf = mix(uColorB, uColorA, clamp(band * 0.78 + n3(vLocal * 7.2) * 0.1225, 0.0, 1.0));
    float ndl = dot(N, uSunDir);
    vec3 lit = surf * (vec3(0.025, 0.036, 0.05) + vec3(1.0, 0.89, 0.75) * smoothstep(-0.14, 0.42, ndl) * 1.05);
    vec3 halo = uAtmo * pow(1.0 - max(dot(N, V), 0.0), 3.4) * (0.95 * smoothstep(-0.08, 0.55, ndl));
    gl_FragColor = vec4(lit + halo, uOpacity);
    #include <colorspace_fragment>
  }
`;

const RING_VERT = `
  varying vec2 vUv;
  varying vec3 vLocal;
  void main() {
    vUv = uv;
    vLocal = position;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
  }
`;

const RING_FRAG = `
  uniform vec3 uColor, uLocalSunDir;
  uniform float uOpacity;
  varying vec2 vUv;
  varying vec3 vLocal;
  void main() {
    float norm = clamp((length(vLocal.xy) - 1.32) / (2.18 - 1.32), 0.0, 1.0);
    float edge = smoothstep(0.0, 0.14, norm) * (1.0 - smoothstep(0.84, 1.0, norm));
    float bands = 0.55 + 0.45 * sin(norm * 38.0) * cos(norm * 13.0);
    float gap = 0.35 + 0.65 * smoothstep(0.03, 0.05, abs(norm - 0.58));
    float proj = dot(vLocal, uLocalSunDir);
    float shadow = proj < 0.0 ? mix(0.14, 1.0, smoothstep(0.92, 1.08, sqrt(max(0.0, dot(vLocal, vLocal) - proj * proj)))) : 1.0;
    float alpha = edge * bands * gap * 0.44 * uOpacity;
    if (alpha < 0.005) discard;
    gl_FragColor = vec4(uColor * (0.7 + 0.35 * norm) * shadow, alpha);
    #include <colorspace_fragment>
  }
`;

export function makeRockMaterial(kind: RockKind): T.ShaderMaterial {
  const pal = ROCK_PALETTE[kind];
  return new T.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    uniforms: {
      uRockOpacity: { value: 1 },
      uBase: { value: new T.Color(pal.base) },
      uRidge: { value: new T.Color(pal.ridge) },
      uVein: { value: new T.Color(pal.vein) },
      uCrack: { value: new T.Color(pal.crack) },
      uMetal: { value: pal.metalness },
      uVeinMode: { value: pal.veinMode },
      uBump: { value: pal.bump },
      uSunDir: { value: SUN_DIR },
      uNebulaColor: { value: new T.Color("#d69249") },
      uNebulaIntensity: { value: 0 },
    },
    vertexShader: ROCK_VERT,
    fragmentShader: ROCK_FRAG,
  });
}

export function makePlanetMaterial(): T.ShaderMaterial {
  return new T.ShaderMaterial({
    transparent: true,
    depthWrite: true,
    uniforms: {
      uColorA: { value: new T.Color("#7b624d") },
      uColorB: { value: new T.Color("#3e4e5c") },
      uAtmo: { value: new T.Color("#d7a570") },
      uSunDir: { value: SUN_DIR },
      uOpacity: { value: 1 },
    },
    vertexShader: PLANET_VERT,
    fragmentShader: PLANET_FRAG,
  });
}

export function makeRingMaterial(): T.ShaderMaterial {
  return new T.ShaderMaterial({
    side: T.DoubleSide,
    transparent: true,
    depthWrite: false,
    uniforms: {
      uColor: { value: new T.Color("#c6a582") },
      uLocalSunDir: { value: SUN_DIR.clone() },
      uOpacity: { value: 1 },
    },
    vertexShader: RING_VERT,
    fragmentShader: RING_FRAG,
  });
}
