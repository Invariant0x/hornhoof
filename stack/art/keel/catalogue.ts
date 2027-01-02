// Manual asset build for the shipyard. One real render per module and
// furniture variant, from the same packed geometry and material as the bridge.
import { modules } from "./yard-drawing.js";
import * as T from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { MeshoptDecoder } from "three/examples/jsm/libs/meshopt_decoder.module.js";
import {
  surface,
  commandChart,
  partition,
  rooms,
  standaloneAssets,
} from "../../../src/slices/directions/ship/flight/ui/web";

/** The service group is batched across both walls. Keep the starboard lockers
 * when the galley at the opposite wall moves into its own compartment. */
function pilotFittings(pilot: T.Object3D) {
  const service = pilot.getObjectByName("Service")!;
  const supplies = pilot.getObjectByName("RawSupplies")!;
  const table = pilot.getObjectByName("Table")!;
  const keepsakes = pilot.getObjectByName("Keepsakes")!;
  const refit: Array<(moved: boolean) => void> = [];
  pilot.updateMatrixWorld(true);
  service.traverse((mesh) => {
    if (!(mesh instanceof T.Mesh)) return;
    const g = mesh.geometry as T.BufferGeometry;
    const position = g.getAttribute("position");
    const all = g.getIndex()!;
    const locker: number[] = [];
    const v = new T.Vector3();
    for (let j = 0; j < all.count; j += 3) {
      if (v.fromBufferAttribute(position, all.getX(j)).applyMatrix4(mesh.matrixWorld).z > 0)
        locker.push(all.getX(j), all.getX(j + 1), all.getX(j + 2));
    }
    const kept = new T.Uint32BufferAttribute(locker, 1);
    refit.push((moved) => g.setIndex(moved ? kept : all));
  });
  return (built: ReadonlySet<number>) => {
    const moved = built.has(11);
    for (const change of refit) change(moved);
    supplies.visible = !moved;
    table.visible = keepsakes.visible = !built.has(12);
  };
}

async function drawing(scene: T.Scene, pilot: T.Group) {
  const yard = await modules(["/kit/frame-kit.glb", "/kit/envelope-kit.glb"]);
  const worker = new Worker("/keel-worker.js");
  const light = new T.DirectionalLight(0xffeddc, 3.3);
  light.position.set(-4, 10, 5);
  const rim = new T.DirectionalLight(0xbedfff, 3);
  rim.position.set(3, 4, -5);
  scene.add(pilot, yard.root, light, rim, new T.HemisphereLight(0xeaf5ff, 0x92857a, 1.46));
  const middle = new T.Vector3();
  async function drawRoom(id: number) {
    const room = rooms.find((r) => r.id === id)!;
    const { x, y, w } = room;
    const d = Math.max(3.7, room.d);
    middle.set(x, 1.1, -y);
    pilot.visible = id === 1;
    pilot.position.set(x, 0, -y);
    yard.root.visible = id !== 1;
    if (id === 1) return;
    const answer = await new Promise((resolve, reject) => {
      const timer = window.setTimeout(() => reject(new Error("Module timed out: " + id)), 20_000);
      worker.onmessage = ({ data }) => {
        clearTimeout(timer);
        if (data.modules?.length !== 1 || data.modules[0].id !== id || !data.standing?.names?.length) {
          reject(new Error(data.error ?? "Missing hull for module " + id));
        } else resolve(data);
      };
      worker.onerror = (e) => reject(new Error(e.message));
      // A module needs an incoming connection. Keep the support outside the render.
      const end = [x + w / 2, y];
      const start = [x + w / 2 + 0.72, y];
      const support = { id: 0, x: start[0]! + 6, y, w: 12, d: 4.8, turn: 0 };
      const link = { a: 0, b: id, outlet: "0.0", inlet: id + ".0", gap: 0, start, end, normal: [-1, 0] };
      const plan = { rooms: [support, { id, x, y, w, d, turn: 0 }], links: [link] };
      worker.postMessage({ id, plan, opening: 1, only: [id], again: true });
    });
    yard.show(answer);
  }
  return { worker, yard, middle, drawRoom };
}

async function catalogue() {
  const { keelModel: model, expansionModel: expansion, finishes: finishUrl,
    plates: plateUrl, patina: texture } = await standaloneAssets();
  const w = 704,
    h = 440;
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
  const cameraVector = new T.Vector3(-0.51, 0.91, 0.94).normalize().multiplyScalar(40);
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
  const display = new T.Group();
  scene.add(display);
  const ring = commandChart(display);
  const pilot = (await loader.loadAsync("/pilot.glb")).scene;
  pilot.rotation.y = -Math.PI / 2;
  for (const item of pilot.children) {
    item.visible = !["Roof", "StarboardWall", "EngineL", "EngineR", "Hull", "SideR"].includes(item.name);
  }
  const fittings = pilotFittings(pilot);
  const { worker, yard, middle, drawRoom } = await drawing(scene, pilot);
  const assets = [...Array.from({ length: 26 }, (_, i) => [i + 1]), [1, 11], [1, 12], [1, 11, 12], [10, 12]];
  camera.position.copy(cameraVector);
  camera.lookAt(0, 0, 0);
  camera.updateMatrixWorld();
  const inverse = camera.matrixWorldInverse.clone();
  const p = new T.Vector3(),
    bounds = new T.Box3();
  const views = new Set<string>();
  for (const [i, ids] of assets.entries()) {
    bounds.makeEmpty();
    const id = ids[0]!;
    await drawRoom(id);
    const room = rooms.find((r) => r.id === id)!;
    const fitted = new Set(ids);
    if (id === 1) fittings(fitted);
    const allocated = new Map<T.Texture, ImageBitmap>();
    for (const { mesh, ranges } of parts) {
      const source = ranges.section(id, fitted);
      // Keep the arranged contents. The kit supplies the floor, walls, hatches and envelope.
      const pos = mesh.geometry.getAttribute("position");
      const codes = mesh.geometry.getAttribute("color");
      const list: number[] = [];
      // Reject a whole face at the boundary, never a single vertex of it.
      const inside = (a: number) => {
        // Select only the replacement workbench for the new pilot shell.
        if (id === 1) return Math.round(codes.getY(a) * 255) === 11;
        p.fromBufferAttribute(pos, a).applyMatrix4(mesh.matrixWorld);
        return (
          Math.round(codes.getZ(a) * 255) < 16 &&
          p.y >= 0.052 &&
          p.y < 2.38 &&
          Math.abs(p.x - room.x) < room.w / 2 - 0.09 &&
          Math.abs(p.z + room.y) < room.d / 2 - 0.09
        );
      };
      for (let j = 0; j < source.length; j += 3) {
        const a = source[j]!,
          b = source[j + 1]!,
          c = source[j + 2]!;
        if (inside(a) && inside(b) && inside(c)) list.push(a, b, c);
      }
      mesh.visible = list.length > 0;
      if (!mesh.visible) continue;
      const material = mesh.material as T.ShaderMaterial;
      // Align the workbench with the new port wall, leaving the hatch clear.
      if (id === 1) material.uniforms.poses!.value[1].z = 2.55;
      const map = material.uniforms.atlas!.value as T.Texture;
      const jpeg = sources.get(map.name);
      if (jpeg && !allocated.has(map)) {
        const pixels = await createImageBitmap(jpeg, {
          colorSpaceConversion: "none",
          premultiplyAlpha: "none",
        });
        map.image = pixels;
        map.needsUpdate = true;
        allocated.set(map, pixels);
      }
      const index = mesh.geometry.getIndex()!;
      index.array.set(list);
      index.needsUpdate = true;
      mesh.geometry.setDrawRange(0, list.length);
    }
    for (const dx of [-1, 1])
      for (const dz of [-1, 1])
        for (const y of [-0.42, 2.84]) {
          bounds.expandByPoint(
            p
              .set(room.x + dx * (room.w / 2 + 0.2), y, -room.y + dz * (room.d / 2 + 0.2))
              .applyMatrix4(inverse),
          );
        }
    const size = bounds.getSize(new T.Vector3());
    const target = bounds.getCenter(new T.Vector3()).applyMatrix4(inverse.clone().invert());
    const d = Math.max((size.x * h) / w, size.y) * 0.539;
    camera.position.copy(cameraVector).add(target);
    camera.lookAt(target);
    camera.left = -(camera.right = (d * w) / h);
    camera.bottom = -(camera.top = d);
    camera.updateProjectionMatrix();
    camera.updateMatrixWorld();
    yard.look(camera, middle, 1);
    ring(1, id === 3);
    renderer.render(scene, camera);
    if (!renderer.info.render.triangles) throw new Error("Empty view for module " + id);
    const tile = renderer.domElement.toDataURL("image/webp", 0.65);
    if (views.has(tile)) throw new Error("Duplicate view for " + ids.join("/"));
    views.add(tile);
    ctx.drawImage(renderer.domElement, (i % 6) * w, Math.floor(i / 6) * h, w, h);
    for (const [map, pixels] of allocated) {
      map.dispose();
      pixels.close();
      map.image = null;
    }
  }
  worker.terminate();
  renderer.dispose();
  return sheet.toDataURL("image/webp", 0.931);
}
Object.assign(window, { catalogue });
