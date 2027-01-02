// Offline artist tool. Only explicitly CC0 MakeHuman system assets are read.
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { join } from "node:path";

const parts = [
  ["hair", "ponytail01"],
  ["hair", "long01"],
  ["hair", "braid01"],
  ["hair", "bob01"],
  ["hair", "short01"],
  ["hair", "short02"],
  ["hair", "afro01"],
  ["eyelashes", "eyelashes01"],
  ["eyebrows", "eyebrow001"],
];
const skin = [
  "young_caucasian_female2",
  "young_caucasian_male2",
  "middleage_caucasian_female",
  "old_caucasian_male",
];
function read(path) {
  const text = readFileSync(path, "utf8");
  if (!text.slice(0, 700).includes("explicitly released as CC0"))
    throw Error("Unverified licence " + path);
  return text;
}
function photo(source) {
  const material = read(source);
  const item = material.match(/^diffuseTexture +([^ \n\r]+)/m)?.[1];
  if (!item || !/^[\w-]+\.png$/.test(item)) throw Error("Unexpected material path");
  return join(source, "..", item);
}

function obj(source) {
  const vertices = [],
    uv = [],
    faces = [];
  let group;
  for (const line of read(source).split("\n")) {
    const values = line.trim().split(/\s+/),
      key = values.shift();
    if (key === "g") group = values[0];
    if (key === "v") vertices.push(values.map(Number));
    if (key === "vt") uv.push(values.map(Number));
    if (key === "f")
      faces.push({ group, polygon: values.map((p) => p.split("/").map((x) => Number(x) - 1)) });
  }
  return { vertices, uv, faces };
}

function fit(path, base, count) {
  const source = read(path);
  const scale = [0, 1, 2].map((index) => {
    const row = source.split("\n").find((line) => line.startsWith("xyz"[index] + "_scale"));
    if (!row) return 1;
    const [a, b, factor] = row.trim().split(/\s+/).slice(1).map(Number);
    return Math.abs(base[a][index] - base[b][index]) / factor;
  });
  const fitted = [];
  for (const line of source.split(/^verts.*$/m)[1].split("\n")) {
    if (!/^\s*\d+/.test(line)) continue;
    const row = line.trim().split(/\s+/).map(Number);
    fitted.push(
      row.length === 1
        ? base[row[0]]
        : [0, 1, 2].map(
            (i) =>
              base[row[0]][i] * row[3] +
              base[row[1]][i] * row[4] +
              base[row[2]][i] * row[5] +
              scale[i] * (row[6 + i] || 0),
          ),
    );
    if (fitted.length === count) break;
  }
  if (fitted.length !== count || fitted.some((p) => !p.every(Number.isFinite)))
    throw Error("Incomplete hair map " + path);
  return fitted;
}
// All inputs use decimetres. Origin is the midpoint of the eyes on the
// MakeHuman bind mesh. This lets the same cards follow each individual jaw.
function align([x, y, z]) {
  return [0.0848 + (z - 1.24535) * 0.104, (y - 7.28415) * 0.094, -x * 0.1066];
}
function pack(geo, points) {
  const data = [],
    indices = [],
    byPair = new Map();
  for (const { polygon } of geo.faces) {
    const ids = polygon.map(([ix, u]) => {
      const key = ix + "/" + u;
      if (!byPair.has(key)) {
        byPair.set(key, data.length / 5);
        const [x, y, z] = align(points[ix]);
        const pair = geo.uv[u];
        data.push(x, y, z, pair[0], 1 - pair[1]);
      }
      return byPair.get(key);
    });
    for (let j = 1; j < ids.length - 1; j++) indices.push(ids[0], ids[j], ids[j + 1]);
  }
  if (data.length / 5 >= 65536 || indices.length > 65535)
    throw Error("Card mesh requires more than 16-bit indices");
  const words = new Int16Array([
    data.length / 5,
    indices.length,
    ...data.map((v, i) => Math.round(v * (i % 5 < 3 ? 48000 : 32000))),
    ...indices,
  ]);
  return Buffer.from(words.buffer).toString("base64");
}

export function prepare(folder) {
  const path = join(folder, "base.obj"),
    base = obj(path);
  if (
    createHash("sha256").update(readFileSync(path)).digest("hex") !==
    "8e761e6624b8f54536409135d1636da63b32486a90d4897f84e121d144f6fb4c"
  )
    throw Error("Unexpected MakeHuman topology");
  const triangles = [];
  for (const { polygon, group } of base.faces) {
    if (group !== "body") continue;
    // Only the anterior facial region is sampled from a skin texture.
    if (polygon.some(([v]) => base.vertices[v][1] < 6.16 || base.vertices[v][2] < 0.39)) continue;
    const verts = polygon.map(([v, u]) => [...align(base.vertices[v]), ...base.uv[u]]);
    for (let i = 1; i < verts.length - 1; i++) triangles.push([verts[0], verts[i], verts[i + 1]]);
  }
  const assets = join(folder, "system");
  const files = [],
    cards = {};
  for (const [kind, id] of parts) {
    const prefix = join(assets, kind, id, id);
    const geo = obj(prefix + ".obj");
    files.push(photo(prefix + ".mhmat"));
    cards[id] = {
      index: files.length - 1,
      data: pack(geo, fit(prefix + ".mhclo", base.vertices, geo.vertices.length)),
    };
  }
  for (const id of skin) files.push(photo(join(assets, "skins", id, id + ".mhmat")));
  files.push(photo(join(assets, "eyes", "materials", "grey.mhmat")));
  const checksums = [
    "fba56bdb36b4a68cd5b01e8afa69c59f52970508e0042d4189562a08c77021cc",
    "665e0bc009f29c2fdeb5e72791e66f6955e2e7b90c317112a6c873f9492cb3c4",
    "950fbf74a861bbb1c50f62a4fe36e999e657252ab5a7aaab55c0ba674f5f36a0",
  ];
  for (const [index, kind] of ["diff", "nor_gl", "rough"].entries()) {
    const asset = join(folder, "denmin_fabric_02_" + kind + "_1k.jpg");
    if (createHash("sha256").update(readFileSync(asset)).digest("hex") !== checksums[index])
      throw Error("Unexpected fabric input");
    files.push(asset);
  }
  return { cards, triangles, files };
}

export async function shadeMaps(triangles) {
  async function image(i) {
    const im = new Image();
    im.src = "/asset-" + i;
    await im.decode();
    return im;
  }
  function canvas(width, height = width) {
    let c = document.createElement("canvas");
    c.width = width;
    c.height = height;
    return c.getContext("2d", { willReadFrequently: true });
  }
  const clip = (n, min = 0, max = 1) => Math.min(max, Math.max(min, n));
  // Convert each reference skin to a front patch using the source topology.
  const N = 448,
    target = canvas(2 * N);
  const nearest = new Float32Array(N * N),
    uv = new Float32Array(N * N * 2);
  for (const tri of triangles) {
    const [A, B, C] = tri.map(([x, y, z, u, v]) => [
      N * (0.5 - z / 0.17),
      N * ((0.067 - y) / 0.19),
      x,
      u,
      1 - v,
    ]);
    const [x, y] = A;
    const dx = B[0] - x,
      dy = B[1] - y,
      sx = C[0] - x,
      sy = C[1] - y;
    const det = dx * sy - sx * dy;
    if (Math.abs(det) < 0.000001) continue;
    const startX = Math.max(0, Math.floor(Math.min(x, B[0], C[0]))),
      endX = Math.min(N, Math.ceil(Math.max(x, B[0], C[0])));
    const startY = Math.max(0, Math.floor(Math.min(y, B[1], C[1]))),
      endY = Math.min(N, Math.ceil(Math.max(y, B[1], C[1])));
    for (let row = startY; row < endY; row++)
      for (let col = startX; col < endX; col++) {
        const u = ((col + 0.5 - x) * sy - (row + 0.5 - y) * sx) / det;
        const v = (dx * (row + 0.5 - y) - dy * (col + 0.5 - x)) / det;
        if (u < 0 || v < 0 || u + v > 1) continue;
        const k = row * N + col,
          blend = (i) => (1 - u - v) * A[i] + u * B[i] + v * C[i];
        const depth = blend(2);
        if (depth <= nearest[k]) continue;
        nearest[k] = depth;
        uv[k * 2] = blend(3);
        uv[k * 2 + 1] = blend(4);
      }
  }
  for (let i = 0; i < 4; i++) {
    const source = await image(9 + i);
    const c = canvas(source.width, source.height),
      w = c.canvas.width,
      h = c.canvas.height;
    c.drawImage(source, 0, 0);
    const data = c.getImageData(0, 0, w, h).data;
    c.canvas.width = c.canvas.height = 1;
    const out = target.createImageData(N, N),
      pixels = out.data;
    let mean = [0, 0, 0],
      count = 0;
    for (let k = 0; k < N * N; k++) {
      const x = clip(uv[k * 2] * w - 0.5, 0, w - 1.1),
        y = clip(uv[k * 2 + 1] * h - 0.5, 0, h - 1.1);
      const ix = Math.floor(x),
        iy = Math.floor(y),
        src = (ix + iy * w) * 4;
      const p = x - ix,
        q = y - iy,
        s = Math.floor(k / N),
        u = k % N;
      const cheek = s > 179 && s < 228 && u > 90 && u < 147;
      for (let a = 0; a < 3; a++) {
        const v = src + a;
        const colour =
          (1 - q) * ((1 - p) * data[v] + p * data[v + 4]) +
          q * ((1 - p) * data[v + w * 4] + p * data[v + w * 4 + 4]);
        pixels[k * 4 + a] = nearest[k] ? colour : 128;
        if (cheek) mean[a] += colour;
      }
      if (cheek) count++;
      pixels[k * 4 + 3] = 255;
    }
    const avg = mean.map((n) => n / count);
    for (let k = 0; k < N * N; k++) {
      for (let j = 0; j < 3; j++) {
        const val = pixels[k * 4 + j];
        pixels[k * 4 + j] = nearest[k] ? clip(128 + 1.066 * (val - avg[j]), 16, 227) : 128;
      }
    }
    target.putImageData(out, (i % 2) * N, Math.floor(i / 2) * N);
  }
  const face = target.canvas.toDataURL("image/webp", 0.935);
  target.canvas.width = target.canvas.height = 1;
  const R = 512,
    atlas = canvas(R * 3),
    part = canvas(R);
  for (let k = 0; k < 9; k++) {
    const source = await image(k);
    part.clearRect(0, 0, R, R);
    part.imageSmoothingQuality = "high";
    part.drawImage(source, 2, 2, R - 4, R - 4);
    const layer = part.getImageData(0, 0, R, R),
      data = layer.data;
    let a = 0,
      b = 0;
    for (let j = 0; j < data.length; j += 4) {
      const alpha = data[j + 3] / 255;
      a += data[j] * alpha;
      b += alpha;
    }
    const mean = a / b;
    for (let j = 0; j < data.length; j += 4) {
      const y = clip(128 + (data[j] - mean) * 1.26, 24, 240);
      // Red stores coverage, green and blue store dry pigment brightness.
      const alpha = data[j + 3];
      data[j] = alpha;
      data[j + 1] = data[j + 2] = alpha ? y : 128;
      data[j + 3] = 255;
    }
    atlas.putImageData(layer, (k % 3) * R, Math.floor(k / 3) * R);
  }
  const hair = atlas.canvas.toDataURL("image/webp", 0.927);
  atlas.canvas.width = atlas.canvas.height = 1;
  const eyes = await image(13),
    iris = canvas(160);
  iris.drawImage(
    eyes,
    eyes.width * 0.581,
    eyes.height * 0.179,
    eyes.width * 0.247,
    eyes.height * 0.247,
    0,
    0,
    160,
    160,
  );
  // Reduce the CC0 denim maps to thread brightness and tangent slopes.
  const side = 768,
    c = canvas(side);
  const cloth = await Promise.all([14, 15, 16].map(image));
  const [albedo, normal, rough] = cloth.map((tex) => {
    c.drawImage(tex, 0, 0, side, side);
    return c.getImageData(0, 0, side, side).data;
  });
  const combined = c.createImageData(side, side);
  const mean = (list, chan) => list.reduce((n, v, i) => (i % 4 === chan ? n + v : n), 0) / (side * side);
  const dark = mean(albedo, 1),
    matte = mean(rough, 0);
  for (let i = 0; i < albedo.length; i += 4) {
    const contrast = (albedo[i + 1] - dark) * 1.67 + (rough[i] - matte) * 0.17;
    combined.data[i] = clip(128 + contrast, 38, 227);
    combined.data[i + 1] = normal[i];
    combined.data[i + 2] = normal[i + 1];
    combined.data[i + 3] = 255;
  }
  c.putImageData(combined, 0, 0);
  return {
    face,
    hair,
    eye: iris.canvas.toDataURL("image/webp", 0.952),
    cloth: c.canvas.toDataURL("image/webp", 0.91),
  };
}
