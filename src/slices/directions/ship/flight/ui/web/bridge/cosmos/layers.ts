// Scene layer builders, shared rock-pool synchronization, and explicit disposal for space.ts.

import * as T from "three";
import panoramaUrl from "../../assets/models/deepspace.jpg";
import nebulaUrl from "../../assets/models/nebula.png";
import { type Tools } from "../parts";
import { makePlanetMaterial, makeRingMaterial, makeRockMaterial, SUN_DIR } from "./materials";
import { buildAsteroidGeometry } from "./rockGeometry";
import { nebulaVolume, nebulaShader } from "./nebula";
import { panoramaGLSL } from "./panorama";
import { film } from "../pilot/film";
import type { CosmosSample, PlanetSample, RockKind, Vec3 } from "./types";

const SKY_VERT = `varying vec3 dir; void main(){dir=position;gl_Position=projectionMatrix*viewMatrix*vec4(position,1.0);}`;
const SKY_FRAG = `
  varying vec3 dir;
  ${panoramaGLSL}
  uniform vec3 uNebulaColor;
  uniform float skyGain, uFlightTime;
  uniform float uNebulaIntensity;
  ${nebulaShader}
  void main(){
    vec3 r=normalize(dir);
    vec3 base=starlight(r)*skyGain;
    if (uFlightTime > 0.) {
      // A restrained glint anchored to the brightest points in the atlas.
      float luminous = max(max(base.r, base.g), base.b);
      float phase = dot(r, vec3(153.4, 87.2, 115.5));
      float pulse = sin(phase + uFlightTime * 1.42) * sin(phase * .59 - uFlightTime * .73);
      base *= 1. + .105 * smoothstep(.22, .79, luminous) * pulse;
    }
    if (uNebulaIntensity > 0.) base = crossCloud(base, r);
    gl_FragColor=vec4(base,1.);
    #include <colorspace_fragment>
  }
`;

const STAR_VERT = `
  attribute float seed, temp;
  varying float lum, vTemp;
  uniform float time, density, travel;
  uniform vec2 drift;
  void main(){
    vec3 p = position;
    float w = seed * seed * seed;
    float phase = length(p.yz) > 22. ? drift.x : drift.y;
    p.x = mod(p.x + 56. - phase * 112., 112.) - 56.;
    float k = travel * (1. - smoothstep(38., 56., abs(p.x))) * (.33 + 9. / max(7., length(p)));
    gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.0);
    gl_PointSize = clamp(density * (.95 + 1.8 * w) * k, 0.65, 3.6);
    lum = (0.18 + 0.58 * w) * (0.92 + 0.08 * sin(seed * 196.0 + time * (0.65 + seed))) * k;
    vTemp = temp;
  }
`;

const STAR_FRAG = `
  varying float lum, vTemp;
  void main(){
    float a = lum * (1.0 - smoothstep(0.0, 0.5, length(gl_PointCoord - 0.5)));
    vec3 warm = vec3(1.0, 0.84, 0.66), white = vec3(0.94, 0.96, 1.0), cool = vec3(0.68, 0.84, 1.0);
    gl_FragColor = vec4(vTemp < 0.35 ? mix(warm, white, vTemp / 0.35) : mix(white, cool, (vTemp - 0.35) / 0.65), a);
  }
`;

const GLINT_VERT = `
  uniform float drift, activeMotion;
  attribute float age, edge;
  varying float opacity;
  void main(){
    vec3 head = position;
    head.x = mod(head.x + 36. - drift * 72., 72.) - 36.;
    float nearWeight = 1.0 - smoothstep(6.0, 30.0, length(head));
    opacity = (1.0 - edge) * (.12 + .24 * age) * nearWeight * activeMotion;
    head.x += edge * (.06 + .14 * age) * nearWeight;
    gl_Position = projectionMatrix * viewMatrix * vec4(head, 1.0);
  }
`;

const GLINT_FRAG = `varying float opacity; void main(){ gl_FragColor = vec4(0.84, 0.90, 0.98, opacity); }`;

export type RockPoolSample = Readonly<{
  meshVariant: number;
  opacity: number;
  kind: RockKind;
  position: Vec3;
  rotation: Vec3;
  radius: number;
  scale: Vec3;
}>;

export type PlanetSlot = ReturnType<typeof createPlanetPool>["slots"][number];

export function createSkyDomeAndProbe(
  scene: T.Scene,
  loader: T.TextureLoader,
  basis: T.Matrix3,
) {
  const image = document.createElement("canvas");
  image.width = 1024;
  image.height = 512;
  const probe = new T.CanvasTexture(image);
  probe.wrapS = T.RepeatWrapping;
  probe.colorSpace = T.SRGBColorSpace;
  let skyImage: CanvasImageSource | null = null;
  let lastIntensity = -1, lastColor = "";

  const repaintProbe = (intensity: number, color: string) => {
    if (!skyImage || (Math.abs(intensity - lastIntensity) < 0.015 && color === lastColor)) return;
    lastIntensity = intensity;
    lastColor = color;
    const c = image.getContext("2d");
    if (!c) return;
    c.imageSmoothingEnabled = true;
    c.imageSmoothingQuality = "high";
    c.globalCompositeOperation = "source-over";
    c.globalAlpha = 1;
    c.drawImage(skyImage, 0, 0, image.width, image.height);
    if (intensity > 0.01) {
      c.globalAlpha = Math.min(0.42, intensity * 0.36);
      const grad = c.createRadialGradient(
        image.width * 0.52, image.height * 0.46, image.height * 0.08,
        image.width * 0.5, image.height * 0.5, image.width * 0.65,
      );
      grad.addColorStop(0, color);
      grad.addColorStop(1, "rgba(0,0,0,0)");
      c.fillStyle = grad;
      c.fillRect(0, 0, image.width, image.height);
      c.globalAlpha = 1;
    }
    probe.needsUpdate = true;
  };

  const sky = loader.load(panoramaUrl, (source) => {
    skyImage = source.image as CanvasImageSource;
    repaintProbe(0, "#d69249");
  });
  sky.colorSpace = T.SRGBColorSpace;
  sky.minFilter = T.LinearMipmapLinearFilter;
  sky.wrapS = T.RepeatWrapping;

  const clouds = nebulaVolume(loader.load(nebulaUrl));

  const skyMat = new T.ShaderMaterial({
    side: T.BackSide,
    depthWrite: false,
    depthTest: false,
    uniforms: {
      ...clouds.uniforms,
      sky: { value: sky },
      galaxy: { value: basis },
      skyGain: { value: film.sky.gain },
      uFlightTime: { value: 0 },
      uNebulaColor: { value: new T.Color("#d69249") },
      uNebulaIntensity: { value: 0 },
    },
    vertexShader: SKY_VERT,
    fragmentShader: SKY_FRAG,
  });
  const dome = new T.Mesh(new T.SphereGeometry(300, 64, 32), skyMat);
  dome.renderOrder = -4;
  scene.add(dome);
  return { probe, sky, clouds, skyMat, repaintProbe };
}

function mountAdditiveBuffer(
  scene: T.Scene,
  points: boolean,
  attrs: ReadonlyArray<readonly [string, Float32Array, number]>,
  vert: string,
  frag: string,
  uniforms: Record<string, T.IUniform>,
) {
  const geo = new T.BufferGeometry();
  for (const [name, data, size] of attrs) geo.setAttribute(name, new T.BufferAttribute(data, size));
  const mat = new T.ShaderMaterial({ uniforms, transparent: true, depthWrite: false, blending: T.AdditiveBlending, vertexShader: vert, fragmentShader: frag });
  const obj = points ? new T.Points(geo, mat) : new T.LineSegments(geo, mat);
  obj.frustumCulled = false;
  scene.add(obj);
  return mat;
}

export function createStarPoints(scene: T.Scene, tools: Tools, count: number) {
  const xyz = new Float32Array(count * 3);
  const seeds = new Float32Array(count);
  const temps = new Float32Array(count);
  for (let i = 0; i < count; i++) {
    const d = tools.rand() * 2 * Math.PI;
    const r = 4.2 + tools.rand() * 34;
    const x = tools.rand() * 2 - 1;
    xyz.set([x * 56, Math.sin(d) * r, Math.cos(d) * r], i * 3);
    seeds[i] = tools.rand();
    temps[i] = tools.rand();
  }
  return mountAdditiveBuffer(
    scene,
    true,
    [["position", xyz, 3], ["seed", seeds, 1], ["temp", temps, 1]],
    STAR_VERT,
    STAR_FRAG,
    { time: { value: 0 }, drift: { value: new T.Vector2() }, density: { value: 1 }, travel: { value: 0 } },
  );
}

export function createSpeedGlints(scene: T.Scene, tools: Tools, glintCount = 260) {
  const streaks = new Float32Array(glintCount * 6);
  const ages = new Float32Array(glintCount * 2);
  const edge = new Float32Array(glintCount * 2);
  for (let i = 0; i < glintCount; i++) {
    const a = tools.rand() * 2 * Math.PI;
    const r = 5.5 + tools.rand() * 20;
    const v = [tools.rand() * 72 - 36, r * Math.sin(a), r * Math.cos(a)];
    streaks.set(v, i * 6);
    streaks.set(v, i * 6 + 3);
    ages[i * 2] = ages[i * 2 + 1] = tools.rand();
    edge[i * 2 + 1] = 1;
  }
  return mountAdditiveBuffer(
    scene,
    false,
    [["position", streaks, 3], ["age", ages, 1], ["edge", edge, 1]],
    GLINT_VERT,
    GLINT_FRAG,
    { drift: { value: 0 }, activeMotion: { value: 0 } },
  );
}

export function createPlanetPool(scene: T.Scene, count = 3) {
  const planetGeo = new T.SphereGeometry(1, 48, 32);
  const ringGeo = new T.RingGeometry(1.32, 2.18, 64);
  const slots = Array.from({ length: count }, () => {
    const group = new T.Group();
    const bodyMat = makePlanetMaterial();
    const ringMat = makeRingMaterial();
    const ring = new T.Mesh(ringGeo, ringMat);
    group.add(new T.Mesh(planetGeo, bodyMat), ring);
    group.visible = false;
    group.renderOrder = -2;
    scene.add(group);
    return { group, bodyMat, ring, ringMat };
  });
  return { planetGeo, ringGeo, slots };
}

export function createRockField(scene: T.Scene) {
  const geometries = Array.from({ length: 7 }, (_, i) => buildAsteroidGeometry(i));
  const materials: Record<RockKind, T.ShaderMaterial> = {
    basalt: makeRockMaterial("basalt"),
    metallic: makeRockMaterial("metallic"),
    ochre: makeRockMaterial("ochre"),
    "ice-veined": makeRockMaterial("ice-veined"),
  };
  const bodies = makeRockPool(scene, 16, 1, geometries[0]!, materials.basalt);
  const shards = makeRockPool(scene, 7, 2, geometries[0]!, materials.basalt);
  return {
    geometries,
    materials,
    update({ asteroids, debris, nebula, distanceKm }: CosmosSample, tint: T.Color) {
      for (const mat of Object.values(materials)) {
        mat.uniforms.uNebulaColor!.value.copy(tint);
        mat.uniforms.uNebulaIntensity!.value = nebula.intensity;
      }
      // The near field is clear at the station. Ease into the first belt.
      const approach = T.MathUtils.smoothstep(distanceKm, 0, 360);
      syncRockPool(bodies, asteroids, geometries, materials, approach);
      syncRockPool(shards, debris, geometries, materials, approach);
    },
  };
}

export function makeRockPool(
  scene: T.Scene,
  count: number,
  renderOrder: number,
  defaultGeo: T.BufferGeometry,
  defaultMat: T.ShaderMaterial,
) {
  return Array.from({ length: count }, () => {
    const mesh = new T.Mesh(defaultGeo, defaultMat);
    // Each rock fades independently even when successive draws share a material.
    mesh.onBeforeRender = () => {
      mesh.material.uniforms.uRockOpacity!.value = mesh.userData.opacity;
      mesh.material.uniformsNeedUpdate = true;
    };
    mesh.visible = false;
    mesh.renderOrder = renderOrder;
    scene.add(mesh);
    return mesh;
  });
}

export function syncRockPool(
  pool: readonly T.Mesh[],
  samples: readonly RockPoolSample[],
  geometries: readonly T.BufferGeometry[],
  materials: Record<RockKind, T.ShaderMaterial>,
  approach = 1,
) {
  for (let i = 0; i < pool.length; i++) {
    const mesh = pool[i]!;
    const sample = samples[i];
    const opacity = (sample?.opacity ?? 0) * approach;
    mesh.visible = opacity > .001;
    if (!sample || !mesh.visible) continue;
    mesh.userData.opacity = opacity;
    mesh.geometry = geometries[sample.meshVariant % geometries.length]!;
    mesh.material = materials[sample.kind];
    mesh.position.set(sample.position[0], sample.position[1], sample.position[2]);
    mesh.rotation.set(sample.rotation[0], sample.rotation[1], sample.rotation[2]);
    mesh.scale.set(
      sample.radius * sample.scale[0],
      sample.radius * sample.scale[1],
      sample.radius * sample.scale[2],
    );
  }
}

export function updatePlanets(
  slots: readonly PlanetSlot[],
  planets: readonly PlanetSample[],
  ringInvQuat: T.Quaternion,
  localSunDir: T.Vector3,
) {
  for (let i = 0; i < slots.length; i++) {
    const slot = slots[i]!;
    const sample = planets[i];
    slot.group.visible = Boolean(sample);
    if (!sample) continue;
    slot.group.position.set(sample.position[0], sample.position[1], sample.position[2]);
    slot.group.scale.setScalar(sample.radius);
    slot.bodyMat.uniforms.uColorA!.value.set(sample.colorA);
    slot.bodyMat.uniforms.uColorB!.value.set(sample.colorB);
    slot.bodyMat.uniforms.uAtmo!.value.set(sample.atmosphere);
    slot.bodyMat.uniforms.uOpacity!.value = sample.opacity;
    slot.ring.visible = sample.hasRing;
    if (!sample.hasRing) continue;
    slot.ring.rotation.set(sample.ringTilt[0], sample.ringTilt[1], 0);
    ringInvQuat.copy(slot.ring.quaternion).invert();
    localSunDir.copy(SUN_DIR).applyQuaternion(ringInvQuat).normalize();
    slot.ringMat.uniforms.uLocalSunDir!.value.copy(localSunDir);
    slot.ringMat.uniforms.uColor!.value.set(sample.ringColor);
    slot.ringMat.uniforms.uOpacity!.value = sample.opacity;
  }
}

export function disposeSpaceLayers(resources: {
  rockGeometries: readonly T.BufferGeometry[];
  rockMaterials: Record<RockKind, T.ShaderMaterial>;
  disposables: ReadonlyArray<{ dispose(): void }>;
}) {
  for (const geo of resources.rockGeometries) geo.dispose();
  for (const mat of Object.values(resources.rockMaterials)) mat.dispose();
  for (const item of resources.disposables) item.dispose();
}
