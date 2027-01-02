// Offline only. Usage: node bake-floor.mjs plan.json wall-main/keel.glb wall-fleet/keel.glb
// Reduce the walkable area of the uncompressed ship GLBs to rows of free spans.
// No meshes, textures or node dependencies are needed by the runtime.
import { readFileSync, writeFileSync } from "node:fs";
const [plan, ...assets] = process.argv.slice(2);
const rooms = JSON.parse(readFileSync(plan, "utf8")).rooms;
const pitch = 0.1;
const radius = 0.188;
const grids = new Map();
const pieces = new Map();
for (const room of rooms) {
  const variants = room.id === 1 ? [0, 1, 2, 3] : room.id === 10 ? [0, 2] : [0];
  grids.set(
    room.id,
    variants.map((v) => {
      const w = Math.floor(room.w / pitch),
        h = Math.floor(room.d / pitch);
      return {
        w,
        h,
        v,
        x: room.x - (pitch * (w - 1)) / 2,
        z: -room.y - (pitch * (h - 1)) / 2,
        pixels: new Uint8Array(w * h),
      };
    }),
  );
}
function side(x, z, a, b) {
  return (x - a[0]) * (b[2] - a[2]) - (z - a[2]) * (b[0] - a[0]);
}
function distance(x, z, a, b) {
  const u = b[0] - a[0],
    v = b[2] - a[2];
  const t = Math.min(1, Math.max(0, ((x - a[0]) * u + (z - a[2]) * v) / (u * u + v * v || 1)));
  return (x - a[0] - t * u) ** 2 + (z - a[2] - t * v) ** 2;
}
function mark(g, a, b, c, kind, pitch = 0.1) {
  const r = kind === 2 ? radius : 0;
  const x0 = Math.max(0, Math.ceil((Math.min(a[0], b[0], c[0]) - g.x - r) / pitch)),
    x1 = Math.min(g.w - 1, Math.floor((Math.max(a[0], b[0], c[0]) - g.x + r) / pitch));
  const z0 = Math.max(0, Math.ceil((Math.min(a[2], b[2], c[2]) - g.z - r) / pitch)),
    z1 = Math.min(g.h - 1, Math.floor((Math.max(a[2], b[2], c[2]) - g.z + r) / pitch));
  for (let j = z0; j <= z1; j++)
    for (let i = x0; i <= x1; i++) {
      const k = i + j * g.w;
      if (g.pixels[k] >= kind) continue;
      const x = g.x + i * pitch,
        z = g.z + j * pitch;
      const p = side(x, z, a, b),
        q = side(x, z, b, c),
        t = side(x, z, c, a);
      if (
        Math.min(p, q, t) >= 0 ||
        Math.max(p, q, t) <= 0 ||
        (r && Math.min(distance(x, z, a, b), distance(x, z, b, c), distance(x, z, c, a)) <= r * r)
      )
        g.pixels[k] = kind;
    }
}
for (const file of assets) {
  const raw = readFileSync(file),
    end = 20 + raw.readUInt32LE(12);
  const json = JSON.parse(raw.toString("utf8", 20, end));
  function attribute(id) {
    const a = json.accessors[id],
      v = json.bufferViews[a.bufferView];
    const type = { 5121: Uint8Array, 5123: Uint16Array, 5125: Uint32Array, 5126: Float32Array }[
      a.componentType
    ];
    return new type(
      raw.buffer,
      raw.byteOffset + end + 8 + (v.byteOffset || 0) + (a.byteOffset || 0),
      a.count * { SCALAR: 1, VEC4: 4, VEC3: 3 }[a.type],
    );
  }
  for (const mesh of json.meshes) {
    if (!["Cabin", "Deck", "Refit"].includes(mesh.name) && !/^Room[0-9]{2}$/.test(mesh.name)) continue;
    for (const p of mesh.primitives) {
      const verts = attribute(p.attributes.POSITION),
        tags = attribute(p.attributes.COLOR_0),
        idx = attribute(p.indices);
      const component = json.accessors[p.attributes.COLOR_0].componentType;
      const toByte = component === 5123 ? 1 / 257 : component === 5126 ? 255 : 1;
      const at = (k) => [verts[k * 3], verts[k * 3 + 1], verts[k * 3 + 2]];
      for (let i = 0; i < idx.length; i += 3) {
        const k = idx[i],
          room = Math.round(tags[4 * k] * toByte),
          gate = Math.round(tags[4 * k + 1] * toByte),
          piece = Math.round(tags[4 * k + 3] * toByte);
        const maps = grids.get(room);
        if (!maps) continue;
        const a = at(k),
          b = at(idx[i + 1]),
          c = at(idx[i + 2]);
        const high = Math.max(a[1], b[1], c[1]),
          low = Math.min(a[1], b[1], c[1]);
        const kind =
          low > -0.08 && high < 0.237 && high - low < 0.08 ? 1 : high > 0.255 && low < 1.684 ? 2 : 0;
        if (!kind) continue;
        // Bake furniture separately so its original location becomes
        // traversable when hidden or moved, including under turned rooms.
        if (piece > 0 && piece < 64) {
          if (kind !== 2) continue;
          if (!pieces.has(piece)) {
            const { x, z, w, h } = maps[0];
            if (w * 2 > 255 || h * 2 > 255) throw Error("Furniture grid too large");
            pieces.set(piece, {
              room,
              gate,
              x,
              z,
              w: w * 2,
              h: h * 2,
              pixels: new Uint8Array(w * h * 4),
            });
          }
          const furniture = pieces.get(piece);
          if (furniture.room !== room || furniture.gate !== gate)
            throw Error("Inconsistent furniture id " + piece);
          mark(furniture, a, b, c, kind, pitch * 0.5);
          continue;
        }
        for (const grid of maps) {
          const dep = gate > 128 ? gate - 128 : gate;
          const bit = dep === 11 ? 1 : dep === 12 ? 2 : 0;
          if (bit && Boolean(grid.v & bit) !== gate < 128) continue;
          if (gate > 128 && !bit) continue;
          mark(grid, a, b, c, kind);
        }
      }
    }
  }
}
const output = {};
for (const [id, list] of grids)
  for (const { w, h, v, pixels } of list) {
    const spans = [];
    for (let j = 1; j < h - 1; j++)
      for (let i = 1; i < w - 1; i++) {
        const start = i;
        while (i < w - 1 && pixels[j * w + i] === 1) i++;
        if (i > start) spans.push(j, start, i);
      }
    output[id + "." + v] = [w, h, Buffer.from(spans).toString("base64")];
  }

// A 5cm stencil preserves every original 10cm sample and supports translated
// and rotated masks without reducing furniture to solid bounding boxes.
const footprints = {};
if (!pieces.size) throw Error("Expected source geometry with tagged furniture");
for (const [code, { room, gate, x, z, w, h, pixels }] of pieces) {
  const spans = [];
  for (let j = 0; j < h; j++)
    for (let i = 0; i < w; i++) {
      const start = i;
      while (i < w && pixels[j * w + i] === 2) i++;
      if (i > start) spans.push(j, start, i);
    }
  footprints[code] = {
    room,
    gate,
    x: +x.toFixed(5),
    z: +z.toFixed(5),
    w,
    h,
    rows: Buffer.from(spans).toString("base64"),
  };
}
writeFileSync(new URL("../../../src/slices/directions/ship/life/ui/web/floor.json", import.meta.url), JSON.stringify(output, null, 2) + "\n");
writeFileSync(new URL("../../../src/slices/directions/ship/life/ui/web/footprints.json", import.meta.url), JSON.stringify(footprints, null, 2) + "\n");
