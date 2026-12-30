// The EXPONENTIAL position filter in gltfpack 0.25 rounds complete XYZ
// vectors. Its declared per-axis bounds can be a few micrometres off.
// Keep the compressed stream intact and measure exactly what the GPU gets.
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js';
import { Box3, BufferAttribute } from 'three';

function positionBuffer(view, bin) {
  const packed = view.extensions.EXT_meshopt_compression;
  const start = packed.byteOffset ?? 0;
  if (packed.buffer !== 0 || packed.byteStride !== 12 || view.byteStride !== 12)
    throw new Error('Expected tightly packed XYZ in the cabin stream');
  const bytes = new Uint8Array(view.byteLength);
  MeshoptDecoder.decodeGltfBuffer(bytes, packed.count, packed.byteStride,
    bin.subarray(start, start + packed.byteLength), packed.mode, packed.filter);
  return bytes.buffer;
}

export async function measuredBounds(glb) {
  await MeshoptDecoder.ready;
  const end = 20 + glb.readUInt32LE(12);
  const doc = JSON.parse(glb.subarray(20, end).toString('utf8'));
  const streams = new Map();
  const box = new Box3();
  for (const mesh of doc.meshes) for (const {attributes, material} of mesh.primitives) {
    if (doc.materials[material]?.normalTexture && attributes.TANGENT === undefined)
      throw new Error(`Missing baked tangent frame on ${mesh.name}`);
    const a = doc.accessors[attributes.POSITION];
    if (a.componentType !== 5126 || a.type !== 'VEC3')
      throw new Error('The cabin needs floating point positions');
    if (!streams.has(a.bufferView))
      streams.set(a.bufferView, positionBuffer(doc.bufferViews[a.bufferView], glb.subarray(end + 8)));
    const xyz = new Float32Array(streams.get(a.bufferView), a.byteOffset ?? 0, a.count * 3);
    box.setFromBufferAttribute(new BufferAttribute(xyz, 3));
    a.min = box.min.toArray();
    a.max = box.max.toArray();
    if (![...a.min, ...a.max].every(Number.isFinite)) throw new Error('Invalid position bounds');
  }
  const json = Buffer.from(JSON.stringify(doc));
  const aligned = Buffer.alloc(Math.ceil(json.length / 4) * 4, 0x20);
  json.copy(aligned);
  const result = Buffer.concat([glb.subarray(0, 20), aligned, glb.subarray(end)]);
  result.writeUInt32LE(result.length, 8);
  result.writeUInt32LE(aligned.length, 12);
  return result;
}
