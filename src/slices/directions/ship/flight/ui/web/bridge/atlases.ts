import * as T from "three";
import type { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import type { Room } from "./plan";
import { unbakeImage, type Job } from "./unbake";

type RoomMap = {
  id: number;
  source: Blob;
  small: T.Texture;
  full?: T.Texture;
  slot: T.IUniform<T.Texture>;
  pending?: boolean;
  failed?: boolean;
  jobs: readonly Job[];
};

function drop(m: RoomMap) {
  if (!m.full) return;
  m.slot.value = m.small;
  m.full.dispose();
  (m.full.image as ImageBitmap).close?.();
  m.full = undefined;
}

// The shell and cabin are shared. Interior fittings and exterior service
// panels share each room's bake. Keep only nearby rooms at full
// resolution. The JPEG bytes stay in the offline bundle at all zoom levels.
export function roomAtlases(compact: boolean, invalidate: () => void) {
  const closedLimit = compact ? 1 : 2;
  const openLimit = closedLimit * 2;
  const sources = new Map<number, Blob>();
  const maps: RoomMap[] = [];
  const eye = new T.Vector3();
  const overviewSize = compact ? 512 : 768;
  let wanted = new Set<RoomMap>();
  let previousOpen: boolean | undefined;
  let previousLid: boolean | undefined;
  let decoding = 0,
    last = -Infinity,
    disposed = false;
  const nameFor = (name?: string) =>
    name === "lid-core" ? 28 : name === "lid-wing" ? 29 : Number(name?.match(/room(\d\d)(?:\.jpg)?$/i)?.[1] ?? 0);
  const decode = (source: Blob, side: number) =>
    createImageBitmap(source, {
      ...(side ? { resizeWidth: side, resizeHeight: side, resizeQuality: "high" as const } : {}),
      premultiplyAlpha: "none",
      colorSpaceConversion: "none",
    });

  function prepare(loader: GLTFLoader) {
    if (typeof createImageBitmap !== "function") return;
    loader.register((parser) => ({
      name: "KeelRoomMaps",
      loadTexture(index) {
        const original = parser.json.images[parser.json.textures[index].source];
        const lid = /^lid(?:\.jpg)?$/i.test(original?.name);
        const name = lid
          ? parser.json.images.some((image: { name?: string }) => image.name?.startsWith("fixtures")) ? "lid-core" : "lid-wing"
          : original?.name;
        const id = nameFor(name);
        if (!id || original.bufferView === undefined) return null;
        return parser.getDependency("bufferView", original.bufferView).then(async (buffer: ArrayBuffer) => {
          const source = new Blob([buffer], { type: original.mimeType });
          let thumb: ImageBitmap;
          try {
            thumb = await decode(source, overviewSize);
          } catch {
            return parser.loadTexture(index);
          }
          if (!disposed) sources.set(id, source);
          const map = new T.Texture(thumb);
          map.flipY = false;
          map.name = name;
          map.needsUpdate = true;
          return map;
        });
      },
    }));
  }

  /** Textures this module streams: the caller must leave their pixels alone. */
  const owns = (map: T.Texture) => sources.has(nameFor(map.name)) && (map.image as ImageBitmap).width <= overviewSize;
  function bind(small: T.Texture, slot: T.IUniform<T.Texture>, jobs: readonly Job[] = []) {
    const id = nameFor(small.name);
    const source = sources.get(id);
    if (!source || (small.image as ImageBitmap).width > overviewSize) return;
    const clean = unbakeImage(small.image as ImageBitmap, jobs);
    if (clean) {
      (small.image as ImageBitmap).close();
      small.image = clean;
      small.needsUpdate = true;
    }
    maps.push({ id, source, small, slot, jobs });
    last = -Infinity;
  }
  async function sharpen(m: RoomMap) {
    m.pending = true;
    decoding++;
    try {
      const pixels = await decode(m.source, compact ? (m.id > 27 ? 2048 : 1536) : 0);
      if (disposed || !wanted.has(m)) {
        pixels.close();
        return;
      }
      // Never resize the live thumbnail in place. The small and full
      // textures have different sources and GPU storage lifetimes.
      const clean = unbakeImage(pixels, m.jobs);
      if (clean) pixels.close();
      const full = new T.Texture(clean ?? pixels);
      full.colorSpace = m.small.colorSpace;
      full.flipY = false;
      full.anisotropy = m.small.anisotropy;
      full.name = m.small.name;
      full.needsUpdate = true;
      m.full = full;
      m.slot.value = full;
      invalidate();
    } catch {
      // A small device can keep flying with the overview UVs.
      m.failed = true;
    } finally {
      m.pending = false;
      decoding--;
      fill();
    }
  }
  // A quick orbit can change the shortlist before the decoder returns.
  // Let stale bitmaps close before starting work for the new camera.
  function fill() {
    if (disposed) return;
    for (const m of wanted) {
      if (decoding >= closedLimit) break;
      if (!m.failed && !m.full && !m.pending) void sharpen(m);
    }
  }
  function update(
    ms: number,
    camera: T.PerspectiveCamera,
    ship: T.Group,
    rooms: readonly Room[],
    height: number,
    open: boolean,
    moved: readonly Room[] = [],
    lidVisible = !open,
  ) {
    if (!maps.length || (open === previousOpen && lidVisible === previousLid && ms - last < 175)) return;
    previousOpen = open;
    previousLid = lidVisible;
    last = ms;
    camera.updateMatrixWorld();
    const candidates: { map: RoomMap; score: number }[] = [];
    const lids: { map: RoomMap; score: number }[] = [];
    // With the lid down only the closest panels need extra detail.
    // Separate enter/leave thresholds prevent changing texture on tiny
    // movements. Keep a selected room stable even during its first decode.
    const enter = open ? 62 : 96;
    const leave = open ? 45 : 70;
    const near = moved.length ? [...rooms, ...moved] : rooms;
    for (const map of maps) {
      if (map.failed) continue;
      const lid = map.id > 27;
      if (lid && !lidVisible) continue;
      const keep = wanted.has(map);
      let score = Infinity;
      for (const r of lid ? rooms : near) {
        if (lid ? Boolean(r.core) !== (map.id === 28) : r.id !== map.id) continue;
        eye.set(r.x, lid ? 2.66 : 1, -r.y).applyMatrix4(ship.matrixWorld).applyMatrix4(camera.matrixWorldInverse);
        const density = (height * camera.projectionMatrix.elements[5]!) / Math.max(1, -2 * eye.z);
        if (density < (lid ? (keep ? 36 : 51) : (keep ? leave : enter))) continue;
        eye.applyMatrix4(camera.projectionMatrix);
        const radius = (Math.hypot(r.w, r.d) * density) / height + (keep ? 0.05 : 0);
        if (Math.abs(eye.x) > 1 + radius / camera.aspect || Math.abs(eye.y) > 1 + radius) continue;
        score = Math.min(score, Math.hypot(eye.x, eye.y) - (keep ? 0.18 : 0));
      }
      if (Number.isFinite(score)) (lid ? lids : candidates).push({ map, score });
    }
    // Keep the lid sharp until it physically clears the cut. Borrow slots
    // from the room budget during the transition instead of allocating more.
    const visibleLids = lids.sort((a, b) => a.score - b.score).slice(0, closedLimit);
    const budget = open ? openLimit - visibleLids.length : closedLimit;
    wanted = new Set(
      [
        ...visibleLids,
        ...candidates.sort((a, b) => a.score - b.score).slice(0, budget),
      ].map((c) => c.map),
    );
    for (const m of maps) if (!wanted.has(m)) drop(m);
    fill();
  }
  function suspend() {
    wanted.clear();
    for (const m of maps) drop(m);
    last = -Infinity;
  }
  function dispose() {
    disposed = true;
    suspend();
    maps.length = 0;
    sources.clear();
  }
  return { prepare, bind, owns, update, suspend, dispose };
}
