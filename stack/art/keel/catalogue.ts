// Manual asset build for the shipyard. One real render per module and
// furniture variant, from the same packed geometry and material as the bridge.
import * as T from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { MeshoptDecoder } from "three/examples/jsm/libs/meshopt_decoder.module.js";
import {
  surface,
  commandChart,
  partition,
  instruments,
  keelModel as model,
  expansionModel as expansion,
  finishes as finishUrl,
  plates as plateUrl,
  patina as texture,
} from "../../../src/slices/directions/ship/flight/ui/web";

async function catalogue() {
  const w = 576,
    h = 360;
  const renderer = new T.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
  renderer.setSize(w * 2, h * 2);
  const sheet = document.createElement("canvas");
  sheet.width = w * 6;
  sheet.height = h * 5;
  const ctx = sheet.getContext("2d")!;
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = "high";
  const scene = new T.Scene(),
    camera = new T.OrthographicCamera(-1, 1, 1, -1, 0.1, 120);
  const cameraVector = new T.Vector3(-0.441, 0.796, 0.876).normalize().multiplyScalar(40);
  const sight = new T.Vector2(cameraVector.x, cameraVector.z).normalize();
  const loader = new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
  // Keep room textures compressed until their turn. Decoding the entire
  // ship at once keeps over a gigabyte of otherwise idle pixel data alive.
  const sources = new Map<string, Blob>();
  loader.register((parser) => ({
    name: "KeelCatalogue",
    loadTexture(index) {
      const source = parser.json.images[parser.json.textures[index].source];
      if (source.bufferView === undefined || !/^room\d{2}(?:\.jpg)?$/i.test(source.name)) return null;
      return parser.getDependency("bufferView", source.bufferView).then((bytes: ArrayBuffer) => {
        const map = new T.Texture();
        map.name = source.name;
        map.flipY = false;
        sources.set(source.name, new Blob([bytes], { type: source.mimeType }));
        return map;
      });
    },
  }));
  const patina = await new T.TextureLoader().loadAsync(texture);
  patina.wrapS = patina.wrapT = T.RepeatWrapping;
  patina.anisotropy = 4;
  const finishes = await new T.TextureLoader().loadAsync(finishUrl);
  finishes.wrapS = finishes.wrapT = T.RepeatWrapping;
  finishes.anisotropy = 4;
  const plates = await new T.TextureLoader().loadAsync(plateUrl);
  plates.flipY = false;
  plates.anisotropy = 4;
  const parts: Array<{ mesh: T.Mesh; ranges: ReturnType<typeof partition> }> = [];
  for (const ref of [model, expansion]) {
    const { scene: asset } = await loader.loadAsync(ref);
    asset.updateMatrixWorld(true);
    asset.traverse((mesh) => {
      if (!(mesh instanceof T.Mesh)) return;
      const map = mesh.material.map as T.Texture;
      map.anisotropy = 8;
      mesh.material.dispose();
      mesh.material = surface(mesh.matrixWorld, map, patina, finishes, plates);
      mesh.material.uniforms.exposure.value = 1.42;
      for (const direction of mesh.material.uniforms.sight.value) direction.copy(sight);
      mesh.frustumCulled = false;
      parts.push({ mesh, ranges: partition(mesh.geometry) });
    });
    scene.add(asset);
  }
  const display = new T.Group(),
    pilot = new T.Group();
  instruments(pilot);
  scene.add(display, pilot);
  const ring = commandChart(display);
  const assets = [
    ...Array.from({ length: 26 }, (_, i) => [i + 1]),
    [1, 11],
    [1, 12],
    [1, 11, 12],
    [10, 12],
  ];
  camera.position.copy(cameraVector);
  camera.lookAt(0, 0, 0);
  camera.updateMatrixWorld();
  const inverse = camera.matrixWorldInverse.clone();
  const p = new T.Vector3(),
    t = new T.Matrix4(),
    bounds = new T.Box3();
  for (const [i, ids] of assets.entries()) {
    bounds.makeEmpty();
    const id = ids[0]!;
    const allocated = new Map<T.Texture, ImageBitmap>();
    for (const { mesh, ranges } of parts) {
      const list = ranges.section(id, new Set(ids));
      mesh.visible = list.length > 0;
      if (!mesh.visible) continue;
      const map = (mesh.material as T.ShaderMaterial).uniforms.atlas!.value as T.Texture;
      const jpeg = sources.get(map.name);
      if (jpeg && !allocated.has(map)) {
        const pixels = await createImageBitmap(jpeg, { colorSpaceConversion: "none", premultiplyAlpha: "none" });
        map.image = pixels;
        map.needsUpdate = true;
        allocated.set(map, pixels);
      }
      const index = mesh.geometry.getIndex()!;
      index.array.set(list);
      index.needsUpdate = true;
      mesh.geometry.setDrawRange(0, list.length);
      const pos = mesh.geometry.getAttribute("position");
      t.multiplyMatrices(inverse, mesh.matrixWorld);
      for (const j of list) bounds.expandByPoint(p.fromBufferAttribute(pos, j).applyMatrix4(t));
    }
    if (bounds.isEmpty()) throw Error("Не найден модуль " + id);
    const size = bounds.getSize(new T.Vector3());
    const target = bounds.getCenter(new T.Vector3()).applyMatrix4(inverse.clone().invert());
    const d = Math.max((size.x * h) / w, size.y) * 0.539;
    camera.position.copy(cameraVector).add(target);
    camera.lookAt(target);
    camera.left = -(camera.right = (d * w) / h);
    camera.bottom = -(camera.top = d);
    camera.updateProjectionMatrix();
    pilot.visible = id === 1;
    ring(1, id === 3);
    renderer.render(scene, camera);
    ctx.drawImage(renderer.domElement, (i % 6) * w, Math.floor(i / 6) * h, w, h);
    for (const [map, pixels] of allocated) {
      map.dispose();
      pixels.close();
      map.image = null;
    }
  }
  renderer.dispose();
  return sheet.toDataURL("image/webp", 0.931);
}
Object.assign(window, { catalogue });
