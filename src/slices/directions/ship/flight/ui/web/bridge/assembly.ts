import { tr } from "./labels";
import * as T from "three";
import { rooms, type Plan } from "./plan";

// The glTF color attribute packs owner, optional neighbouring room, and
// surface class and furnishing code as linear bytes. The atlas and vertices
// are never cloned. Older RGB-only geometry has no movable furniture.
export const gallery = 27;
export function activeRooms(plan: Plan) {
  const active = new Set(plan.ids);
  if (plan.hasGallery) active.add(gallery);
  return active;
}
export function isPresent(owner: number, gate: number, active: ReadonlySet<number>) {
  return active.has(owner) && (gate === 0 || (gate > 128 ? !active.has(gate - 128) : active.has(gate)));
}
export function partition(geometry: T.BufferGeometry) {
  const data = geometry.getAttribute("color");
  const index = geometry.getIndex();
  if (!index || !data) throw Error(tr("У модели нет схемы сборки"));
  const id = (i: number) =>
    Math.round(255 * data.getX(i)) * 65536 +
    Math.round(255 * data.getY(i)) * 256 +
    (data.itemSize === 4 ? Math.round(255 * data.getW(i)) : 255);
  const counts = new Map<number, number>();
  const source = index.array;
  for (let n = 0; n < source.length; n += 3) {
    const key = id(source[n]!);
    counts.set(key, (counts.get(key) ?? 0) + 3);
  }
  const grouped = new Uint32Array(source.length);
  const spans = new Map<number, { start: number; end: number }>();
  let cursor = 0;
  for (const [key, count] of counts) {
    spans.set(key, { start: cursor, end: cursor });
    cursor += count;
  }
  for (let n = 0; n < source.length; n += 3) {
    const span = spans.get(id(source[n]!))!;
    grouped[span.end++] = source[n]!;
    grouped[span.end++] = source[n + 1]!;
    grouped[span.end++] = source[n + 2]!;
  }
  index.setUsage(T.DynamicDrawUsage);
  const select = (visible: (owner: number, gate: number, furniture: number) => boolean) => {
    let cursor = 0;
    for (const [key, { start, end }] of spans) {
      if (!visible(key >> 16, (key >> 8) & 255, key & 255)) continue;
      index.array.set(grouped.subarray(start, end), cursor);
      cursor += end - start;
    }
    index.clearUpdateRanges();
    if (cursor) index.addUpdateRange(0, cursor);
    index.needsUpdate = true;
    geometry.setDrawRange(0, cursor);
  };
  // The shipyard owns an index for just one room. It reuses the live deck's
  // vertex attributes and atlas, and never changes the bridge draw range.
  select.section = (room: number, installed: ReadonlySet<number>) => {
    const indexParts: Uint32Array[] = [];
    let total = 0;
    for (const [key, { start, end }] of spans) {
      const owner = key >> 16,
        neighbor = (key >> 8) & 255;
      if (owner !== room) continue;
      // Shared gangways and attached neighbours are not part of a catalogue object.
      const refit = (owner === 1 || owner === 10) && [11, 12].includes(neighbor & 127);
      const shown = refit
        ? installed.has(neighbor & 127) === neighbor < 128
        : neighbor === 0 || neighbor > 128;
      if (shown) {
        indexParts.push(grouped.subarray(start, end));
        total += end - start;
      }
    }
    const result = new Uint32Array(total);
    let offset = 0;
    for (const indices of indexParts) {
      result.set(indices, offset);
      offset += indices.length;
    }
    return result;
  };
  return select;
}

export function envelope(active: ReadonlySet<number>, layout = rooms) {
  let left = Infinity,
    right = -Infinity,
    lower = Infinity,
    upper = -Infinity;
  for (const r of layout) {
    if (!active.has(r.id)) continue;
    left = Math.min(left, r.x - r.w * 0.5);
    right = Math.max(right, r.x + r.w * 0.5);
    upper = Math.max(upper, r.y + r.d * 0.5);
    lower = Math.min(lower, r.y - r.d * 0.5);
  }
  return {
    x: (left + right) * 0.5,
    z: -(lower + upper) * 0.5,
    width: right - left,
    depth: upper - lower,
  };
}

export function commandChart(parent: T.Group) {
  const rotunda = new T.Group();
  rotunda.position.set(-16.45, 1.958, -1.92);
  parent.add(rotunda);
  const scan = new T.Group();
  rotunda.add(scan);
  const lines = new T.LineBasicMaterial({
    color: 0x9cfcff,
    blending: T.AdditiveBlending,
    transparent: true,
    opacity: 0.57,
    depthWrite: false,
  });
  const vertices: T.Vector3[] = [];
  for (let k = 0; k < 7; k++) {
    const lat = ((k - 3) * Math.PI) / 9,
      y = 0.87 * Math.sin(lat),
      radius = 0.87 * Math.cos(lat);
    for (let j = 0; j < 36; j++)
      for (let l = j; l <= j + 1; l++)
        vertices.push(
          new T.Vector3(radius * Math.cos((l * Math.PI) / 18), y, radius * Math.sin((l * Math.PI) / 18)),
        );
  }
  for (let i = 0; i < 5; i++) {
    for (let j = 0; j < 32; j++)
      for (let l = j; l <= j + 1; l++) {
        const a = (i * Math.PI) / 5,
          b = (l * Math.PI) / 16;
        vertices.push(
          new T.Vector3(
            0.87 * Math.cos(a) * Math.cos(b),
            0.87 * Math.sin(b),
            0.87 * Math.sin(a) * Math.cos(b),
          ),
        );
      }
  }
  const mesh = new T.LineSegments(new T.BufferGeometry().setFromPoints(vertices), lines);
  scan.add(mesh);
  const orb = new T.Mesh(
    new T.SphereGeometry(0.852, 24, 16),
    new T.MeshBasicMaterial({
      color: 0x2ddafa,
      transparent: true,
      opacity: 0.18,
      depthWrite: false,
      blending: T.AdditiveBlending,
    }),
  );
  scan.add(orb);
  const ring = new T.Mesh(
    new T.TorusGeometry(1.131, 0.009, 6, 64),
    new T.MeshBasicMaterial({ color: 0xacffff }),
  );
  ring.rotation.x = 1.21;
  scan.add(ring);
  return (time: number, visible: boolean, centre?: { x: number; y: number }) => {
    if (centre) rotunda.position.set(centre.x, 1.958, -centre.y);
    rotunda.visible = visible;
    scan.rotation.y = time * 0.093;
    mesh.rotation.z = 0.31;
    lines.opacity = 0.53 + Math.sin(time * 0.74) * 0.06;
  };
}
