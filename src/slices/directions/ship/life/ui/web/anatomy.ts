import { unpack } from "./packed";
// CC0 Blender Studio Human Base Meshes v1.4.1. The bake contains only
// a neck, head and baked hemispherical occlusion. All measurements are in metres.
import portraits from "./portraits.json";
import cuts from "./hair.json";

export interface Template {
  p: Int16Array;
  sets: Uint8Array;
  ao: Uint8Array;
  triangles: Uint16Array;
}
function templates(packed: string) {
  const bytes = unpack(packed);
  const reader = new DataView(bytes.buffer);
  let offset = 0;
  function next(): Template {
    const n = reader.getUint16(offset, true),
      faces = reader.getUint16(offset + 2, true);
    offset += 4;
    const p = new Int16Array(bytes.buffer, offset, n * 3);
    offset += 6 * n;
    const sets = bytes.subarray(offset, offset + n);
    offset += n;
    const ao = bytes.subarray(offset, offset + n);
    offset += n;
    const triangles = new Uint16Array(bytes.buffer, offset, faces * 3);
    offset += 6 * faces;
    return { p, sets, ao, triangles };
  }
  return next;
}
function decode() {
  const next = templates(portraits);
  return { woman: { head: next() }, man: { head: next() } };
}
let library: ReturnType<typeof decode> | undefined;
export function form(fine: boolean) {
  library ??= decode();
  return fine ? library.woman : library.man;
}

const growth = unpack(cuts.Beard);
export const beardMask = (vertex: number) => growth[vertex]! / 255;
