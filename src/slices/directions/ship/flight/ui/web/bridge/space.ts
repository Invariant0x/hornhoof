import * as T from "three";
import { film } from "./pilot/film";
import { galaxyBasis } from "./cosmos/panorama";
import { sampleCosmos } from "./cosmos/field";
import type { NebulaPhase } from "./cosmos/types";
import {
  createPlanetPool,
  createRockField,
  createSkyDomeAndProbe,
  createSpeedGlints,
  createStarPoints,
  disposeSpaceLayers,
  updatePlanets,
} from "./cosmos/layers";
import { jetLength, type Thruster } from "./hull/profile";
import { type Tools } from "./parts";

export const ISO = { angle: -0.55, tilt: 0.471 };
export const REAR = { angle: -Math.PI / 2, tilt: 0.236 };
export function bearing(angle: number, tilt: number) {
  return new T.Vector3(Math.sin(angle) * Math.cos(tilt), Math.sin(tilt), Math.cos(angle) * Math.cos(tilt));
}

export type SpaceFrame = Readonly<{
  nebulaIntensity: number;
  nebulaColor: string;
  nebulaPhase: NebulaPhase;
}>;

/** Separate repeat distances, reduced in double precision before sending
 * them to the GPU. Each wraps by exactly one field, even on a very long trip. */
export function travelOffsets(km: number) {
  return { far: (km % 69_269) / 69_269, mid: (km % 4_373) / 4_373, near: (km % 613) / 613 };
}

export function makeSpace(loader: T.TextureLoader, tools: Tools, aspectAtEntry: number) {
  const scene = new T.Scene();
  const camera = new T.PerspectiveCamera(50, 1, 0.1, 450);
  const front = bearing(ISO.angle, ISO.tilt).negate();
  const basis = galaxyBasis(front, aspectAtEntry);
  const sky = createSkyDomeAndProbe(scene, loader, basis);
  const dustStars = createStarPoints(scene, tools, 720);
  const streamMat = createSpeedGlints(scene, tools, 260);
  const planets = createPlanetPool(scene, 3);
  const rocks = createRockField(scene);

  const nebColorObj = new T.Color("#d69249");
  const ringInvQuat = new T.Quaternion();
  const localSunDir = new T.Vector3();
  let cosmos: ReturnType<typeof sampleCosmos> | undefined;

  return {
    scene,
    camera,
    reflection: { texture: sky.probe, basis },
    panorama: { texture: sky.sky, basis },
    draw(
      orientation: T.Quaternion,
      aspect: number,
      time: number,
      density: number,
      zoom: number,
      distanceKm = 0,
      allowMotion = true,
    ): SpaceFrame {
      camera.aspect = aspect;
      camera.fov = (2 * Math.atan(Math.min(film.sky.halfHeight, film.sky.halfWidth / aspect) / Math.pow(zoom, 0.22)) * 180) / Math.PI;
      camera.quaternion.copy(orientation);
      camera.updateProjectionMatrix();

      if (cosmos?.distanceKm !== distanceKm) {
        cosmos = sampleCosmos(distanceKm);
        const { nebula } = cosmos;
        nebColorObj.set(nebula.color);
        sky.clouds.update(nebula);
        sky.skyMat.uniforms.uNebulaColor!.value.copy(nebColorObj);
        sky.skyMat.uniforms.uNebulaIntensity!.value = nebula.intensity;
        sky.repaintProbe(nebula.intensity, nebula.color);
        updatePlanets(planets.slots, cosmos.planets, ringInvQuat, localSunDir);
        rocks.update(cosmos, nebColorObj);
      }

      const offset = travelOffsets(distanceKm);
      const speed = allowMotion ? T.MathUtils.smoothstep(distanceKm, 0, 324) : 0;
      sky.skyMat.uniforms.uFlightTime!.value = speed > 0 ? time : 0;
      dustStars.uniforms.time!.value = allowMotion ? time : 0;
      dustStars.uniforms.drift!.value.set(offset.far, offset.mid);
      dustStars.uniforms.density!.value = density;
      dustStars.uniforms.travel!.value = speed;
      streamMat.uniforms.drift!.value = offset.near;
      streamMat.uniforms.activeMotion!.value = speed;

      return { nebulaIntensity: cosmos.nebula.intensity, nebulaColor: cosmos.nebula.color, nebulaPhase: cosmos.nebula.phase };
    },
    dispose() {
      disposeSpaceLayers({
        rockGeometries: rocks.geometries,
        rockMaterials: rocks.materials,
        disposables: [planets.planetGeo, planets.ringGeo, sky.clouds, sky.sky, dustStars, streamMat, sky.skyMat],
      });
    },
  };
}

// A round jet aligned with each engine. The shader integrates light through
// the exhaust volume along the viewing ray, including from directly astern.
export function plasma(parent: T.Group, tools: Tools) {
  const jets: Array<{ material: T.ShaderMaterial; jet: T.Mesh; halo: T.Sprite }> = [];
  const geo = new T.BoxGeometry(1, 1, 1);
  for (let i = 0; i < 6; i++) {
    const material = new T.ShaderMaterial({
      uniforms: { time: { value: 0 }, phase: { value: i * 2.3 }, throttle: { value: 1 } },
      side: T.FrontSide,
      transparent: true,
      depthWrite: false,
      blending: T.AdditiveBlending,
      vertexShader: `
        varying vec3 eye,surface;
        void main() {
          eye=(inverse(modelMatrix)*vec4(cameraPosition,1.)).xyz;
          surface=position;
          gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);
        }
      `,
      fragmentShader: `
        varying vec3 eye,surface;
        uniform float time,phase,throttle;
        void main(){
          vec3 ray=normalize(surface-eye);
          vec3 end=(sign(ray)*.5-surface)/(ray+vec3(1e-7));
          float dist=min(1.73,min(end.x,min(end.y,end.z)));
          float inner=0.,outer=0.;
          for(int j=0;j<12;j++) {
            vec3 p=surface+dist*ray*((float(j)+.5)/12.);
            float h=.5-p.x;
            float pulse=.86+.08*sin(phase+time*5.-h*12.)+.06*sin(phase-time*3.2+h*23.);
            float w=(.1+.07*h)*pulse;
            float d=dot(p.yz,p.yz)/(w*w);
            float e=max(0.,1.-h);
            inner+=exp(-1.9*d)*e*e*sqrt(e);
            outer+=exp(-.37*d)*e*e;
          }
          vec3 c=vec3(.57,.89,.94)*inner + vec3(.16,.37,.43)*outer*.36;
          gl_FragColor=vec4(c*dist*.198*throttle,1.);
        }
      `,
    });
    const jet = new T.Mesh(geo, material);
    const halo = tools.glow(parent, 0xafdee4, [0, 0, 0], 1, 0.62);
    parent.add(jet);
    jets.push({ jet, material, halo });
  }
  return (time: number, ports: readonly Thruster[], throttle = 1) => {
    for (const [i, { material, jet, halo }] of jets.entries()) {
      const port = ports[i];
      jet.visible = halo.visible = Boolean(port);
      if (!port) continue;
      const { x, y, z, radius: r } = port;
      const len = jetLength(r) * (.14 + .86 * throttle);
      jet.scale.set(len, 2.86 * r, 2.86 * r);
      jet.position.set(x - len * 0.5, z, -y);
      halo.position.set(x - 0.058 * r, z, -y);
      halo.scale.setScalar(r * 3.64);
      material.uniforms.time!.value = time;
      material.uniforms.throttle!.value = throttle;
      halo.material.opacity = (0.52 + Math.sin(time * 3 + i) * 0.037) * throttle;
    }
  };
}
