import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { measuredBounds } from './bounds.mjs';

const models = new URL('../../../../src/slices/directions/ship/flight/ui/web/assets/models/', import.meta.url);
const cabin = await readFile(new URL('pilot-01.glb', models));

function manifest(bytes) {
  return JSON.parse(bytes.subarray(20, 20 + bytes.readUInt32LE(12)).toString('utf8'));
}

test('the packed bounding boxes contain exactly the decoded positions', async () => {
  const positions = manifest(cabin).accessors;
  const measured = manifest(await measuredBounds(cabin)).accessors;
  assert.deepEqual(measured, positions);

  // Corrupt one coordinate in the metadata only. The packed payload must survive the repair.
  const bad = Buffer.from(cabin);
  const json = bad.subarray(20, 20 + bad.readUInt32LE(12));
  const key = Buffer.from('"min":[');
  const start = json.indexOf(key);
  assert.ok(start >= 0);
  const coordinate = start + key.length;
  const digit = coordinate + Number(json.toString("ascii", coordinate, coordinate + 1) === '-');
  json.write(json.toString("ascii", digit, digit + 1) === "9" ? "8" : "9", digit);
  assert.notDeepEqual(manifest(bad).accessors, positions);
  const repaired = await measuredBounds(bad);
  assert.ok(cabin.equals(repaired));
});

test('all machined surfaces carry the tangent frame of their own relief UVs', async () => {
  const terminal = await readFile(new URL('orbital-terminal.glb', models));
  for (const [file, channel] of [[cabin, 1], [terminal, 0]]) {
    const gltf = manifest(file);
    let coated = 0;
    for (const mesh of gltf.meshes) for (const { attributes, material } of mesh.primitives) {
      const map = gltf.materials[material]?.normalTexture;
      if (!map) continue;
      coated++;
      assert.equal(map.texCoord ?? 0, channel);
      const tangent = gltf.accessors[attributes.TANGENT];
      assert.equal(tangent?.type, 'VEC4');
      assert.equal(tangent.count, gltf.accessors[attributes.POSITION].count);
    }
    assert.ok(coated > 0);
  }
});
