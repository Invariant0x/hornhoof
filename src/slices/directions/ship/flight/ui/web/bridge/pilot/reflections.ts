import * as T from "three";
import { panoramaGLSL, type Panorama } from "../cosmos/panorama";
import { film } from "./film";

const panels = new Set(["PortWall", "StarboardWall", "AftWall", "Bow", "EngineL", "EngineR", "Floor"]);

// Borrow the assembled vessel's own metal and light apertures for one probe.
// Work in the bridge axes, independently of the room offset or the camera cut.
function reflectedHull(capture: T.Scene, vessel: T.Group) {
  const plate = new T.MeshLambertMaterial({ vertexColors: true, side: T.DoubleSide });
  const lamps = new Map<T.Material, T.MeshBasicMaterial>();
  vessel.updateWorldMatrix(true, true);
  const local = new T.Matrix4().makeRotationY(-Math.PI / 2).multiply(vessel.matrixWorld.clone().invert());
  vessel.traverse(node => {
    if (!(node instanceof T.Mesh) || node instanceof T.InstancedMesh) return;
    const source = node.material as T.MeshStandardMaterial;
    // The turbine light is switched live at ignition and must not be baked.
    if (source.transparent || source.name === "plasma" || source.name === "podIon") return;
    let material: T.Material;
    if (source.emissiveIntensity > .5 && source.emissive.getHex() !== 0) {
      if (!lamps.has(source)) {
        const color = source.emissive.clone().multiplyScalar(source.emissiveIntensity * film.reflection.grids);
        lamps.set(source, new T.MeshBasicMaterial({ color, side: T.DoubleSide }));
      }
      material = lamps.get(source)!;
    } else {
      let part: T.Object3D | null = node.parent;
      while (part && !part.userData.assembly) part = part.parent;
      if (!panels.has(part?.userData.assembly) || !source.vertexColors) return;
      material = plate;
    }
    const proxy = new T.Mesh(node.geometry, material);
    proxy.matrix.multiplyMatrices(local, node.matrixWorld);
    proxy.matrixAutoUpdate = false;
    capture.add(proxy);
  });
  return () => {
    plate.dispose();
    for (const light of lamps.values()) light.dispose();
  };
}

function dome(panorama: Panorama) {
  const material = new T.ShaderMaterial({
    uniforms: { sky: { value: panorama.texture }, galaxy: { value: panorama.basis } },
    side: T.BackSide,
    vertexShader: `varying vec3 direction;
      void main(){
        direction=position;
        gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);
      }`,
    fragmentShader: `${panoramaGLSL}
      varying vec3 direction;
      void main(){
        gl_FragColor=vec4(starlight(direction)*${film.reflection.sky.toFixed(3)},1.);
      }`,
  });
  return new T.Mesh(new T.SphereGeometry(64, 32, 16), material);
}

// The broad strip source and its narrow louvres are visible in reflections
// only. GGX filtering spreads them according to each alloy's roughness.
function lightBank(capture: T.Scene, point: T.Vector3) {
  const { key, reflection } = film;
  const normal = new T.Vector3(...key.direction).normalize();
  const bar = new T.BoxGeometry(7.6, .23, .05);
  const light = new T.MeshBasicMaterial({ color: new T.Color(key.color).multiplyScalar(reflection.grids) });
  const bank = new T.Group();
  bank.position.copy(point).addScaledVector(normal, 11);
  bank.lookAt(point);
  for (const y of [-.54, 0, .54]) {
    const strip = new T.Mesh(bar, light);
    strip.position.y = y;
    bank.add(strip);
  }
  capture.add(bank);
  return () => { light.dispose(); bar.dispose(); };
}

export function deckReflection(renderer: T.WebGLRenderer, panorama: Panorama, vessel: T.Group) {
  const scene = new T.Scene();
  const position = new T.Vector3(.26, 3.18, .17);
  const stars = dome(panorama);
  stars.position.copy(position);
  const key = new T.DirectionalLight(film.key.color, film.key.open);
  key.position.set(...film.key.direction);
  scene.add(stars, key, new T.HemisphereLight(film.bounce.sky, film.bounce.ground, film.bounce.power));
  const releaseHull = reflectedHull(scene, vessel);
  const releaseBank = lightBank(scene, position);
  const generator = new T.PMREMGenerator(renderer);
  try {
    return generator.fromScene(scene, 0, .05, 85, { size: 256, position });
  } finally {
    generator.dispose();
    releaseHull();
    releaseBank();
    stars.geometry.dispose();
    stars.material.dispose();
  }
}
