import * as T from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";
import stationUrl from "../../assets/models/orbital-terminal.glb?url";
import { departurePose, PORT, terminalVisibility } from "./departure";
import { gangway } from "./gangway";
import { film } from "./film";
import { scatter } from "./scatter";

// The terminal GLB carries its own coloured steel and ambient occlusion.
// A shared screen-door fade avoids sorting its overlapping opaque structures.
function stationMaterials(root: T.Group, visibility: T.IUniform<number>) {
  const materials = new Set<T.Material>();
  root.traverse(node => {
    if (!(node instanceof T.Mesh)) return;
    node.receiveShadow = true;
    materials.add(node.material);
  });
  for (const mat of materials) {
    if (mat.transparent) {
      mat.depthWrite = false;
      mat.side = T.FrontSide;
    }
    if (mat instanceof T.MeshStandardMaterial && mat.emissiveIntensity > 0) {
      if (mat.name === "room") mat.emissiveIntensity = 1.64;
      if (mat.name === "ice") mat.emissiveIntensity = 2.15;
    }
    mat.onBeforeCompile = shader => {
      shader.uniforms.stationVisibility = visibility;
      shader.fragmentShader = "uniform float stationVisibility;\n" + shader.fragmentShader.replace(
        "#include <clipping_planes_fragment>",
        `#include <clipping_planes_fragment>
        if (stationVisibility < 1.) {
          float threshold = fract(52.982 * fract(dot(gl_FragCoord.xy, vec2(.06711056,.00583715))));
          if (threshold > stationVisibility) discard;
        }`,
      ).replace("#include <aomap_fragment>", `
        #include <aomap_fragment>
        #ifdef USE_AOMAP
          reflectedLight.directDiffuse *= mix(1., ambientOcclusion, .59);
          reflectedLight.directSpecular *= mix(1., ambientOcclusion, .45);
        #endif
      `);
    };
  }
  return [...materials].filter(m => m instanceof T.MeshStandardMaterial);
}

function apronLights(root: T.Group) {
  const { station } = film;
  const flood = new T.PointLight(0xd4e5e9, station.flood, 29, 1.92);
  const collar = new T.PointLight(0xffce94, station.collar, 3.7, 2);
  const searchlight = new T.SpotLight(0xd3e4e7, station.searchlight, 11.8, .5, .68, 2);
  searchlight.position.set(-1.73, 4.011, -7.682);
  flood.position.set(-4.2, 7.66, PORT.terminal + 3.76);
  root.add(flood, collar, searchlight, searchlight.target);
  const lenses = scatter(root, [
    ...[-5.814, -1.73, 2.554].flatMap(x =>
      [-.102, .102].map(dx => [x + dx, 4.011, -7.705, .41, 0xc7e5ea] as const)),
    [0, 3.024, -7.696, .39, 0xffd3a3],
  ]);
  return (seconds: number, visibility: number, reach: number) => {
    const swing = T.MathUtils.smoothstep(seconds, .31, 2.88);
    searchlight.target.position.set(-.38 - 5.3 * swing, 1.12 + .85 * swing, -1.08 - 3.11 * swing);
    searchlight.intensity = visibility * station.searchlight * (1 - .74 * swing);
    collar.position.set(.46, PORT.height + 1.3, PORT.terminal + reach - .52);
    flood.intensity = station.flood * visibility;
    collar.intensity = station.collar * visibility;
    lenses.set(.88 * visibility);
  };
}

export function berthModel(asset: T.Group) {
  const root = new T.Group();
  root.name = "OrbitalTerminal";
  // The ship and building share one Blender datum, but not a moving parent.
  asset.rotation.y = -Math.PI / 2;
  const tunnel = gangway();
  root.add(asset, tunnel.root);
  const visibility = { value: 1 };
  const surfaces = stationMaterials(root, visibility);
  const light = apronLights(root);
  let reflection: T.Texture | null = null;

  return {
    root,
    reflect(texture: T.Texture | null) {
      if (reflection === texture) return;
      reflection = texture;
      for (const surface of surfaces) {
        surface.envMap = texture;
        surface.envMapIntensity = film.reflection.terminal;
      }
    },
    update(camera: T.PerspectiveCamera, home: T.Vector3, seconds: number) {
      const { unlocked, reach, setback } = departurePose(seconds);
      tunnel.move(reach, unlocked);
      root.position.set(home.x - setback, 0, home.z);
      visibility.value = terminalVisibility(camera.position.z - home.z, setback);
      root.visible = visibility.value > .001;
      light(seconds, visibility.value, reach);
      // Keep the tight flight depth range outside the berth.
      if (root.visible) {
        camera.near = Math.min(camera.near, 4);
        camera.far += setback + 58;
        camera.updateProjectionMatrix();
      }
    },
  };
}

export function orbitalTerminal(scene: T.Scene, release: (object: T.Object3D) => void, invalidate: () => void) {
  let station: ReturnType<typeof berthModel> | undefined;
  let pending = false, failed = false, disposed = false;

  function request() {
    if (station || failed) return true;
    if (!pending) {
      pending = true;
      const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
      loader.load(stationUrl, ({ scene: asset }) => {
        if (disposed) return release(asset);
        station = berthModel(asset);
        station.root.visible = false;
        scene.add(station.root);
        invalidate();
      }, undefined, error => {
        if (disposed) return;
        failed = true;
        console.error("Orbital terminal unavailable", error);
        invalidate();
      });
    }
    return false;
  }

  function clear() {
    if (!station) return;
    // The cabin owns the reflection texture. Never release it with the station.
    station.reflect(null);
    station.root.removeFromParent();
    release(station.root);
    station = undefined;
    pending = false;
  }

  return {
    ready(pilot: boolean, age?: number) {
      return !pilot || age === undefined || request();
    },
    update(camera: T.PerspectiveCamera, age: number | undefined, berth?: { home: T.Vector3; reflection: T.Texture | null }) {
      if (!station) return;
      if (age === undefined) return clear();
      if (!berth) {
        station.root.visible = false;
        return;
      }
      station.reflect(berth.reflection);
      station.update(camera, berth.home, age);
    },
    dispose() {
      disposed = true;
      clear();
    },
  };
}
