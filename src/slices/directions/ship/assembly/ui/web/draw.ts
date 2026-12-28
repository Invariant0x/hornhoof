import * as T from "three";
import { foundry } from "./foundry";
import { suitRenderer } from "./suit-renderer";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";

export const V = T.Vector3;
export type Vec = T.Vector3;
export const up = new V(0, 1, 0);
export const at = (v: Vec, y: number) => new V(v.x, y, v.z);
export const between = (a: Vec, b: Vec, f: number) => new V().lerpVectors(a, b, f);
export const offset = (a: Vec, dir: Vec, distance: number) => a.clone().addScaledVector(dir, distance);
export const graphite = 0x504a47,
  black = 0x282529,
  steel = 0x858184,
  brass = 0xb47744;
export const amber = 0xffad56,
  ice = 0x87dcf1;

const axis = new V(0, 0, 1);
const identity = new T.Quaternion();

// The construction site never owns a clock. A few dynamic instanced batches
// replace hundreds of scene nodes, even on the largest deck.
export function batch(
  root: T.Group,
  name: string,
  shape: T.BufferGeometry,
  material: T.Material,
  capacity: number,
  defaultFinish = 0,
) {
  const mesh = new T.InstancedMesh(shape, material, capacity);
  mesh.name = name;
  if (name === "Survey") mesh.renderOrder = 7;
  mesh.count = 0;
  mesh.frustumCulled = false;
  mesh.instanceMatrix.setUsage(T.DynamicDrawUsage);
  mesh.setColorAt(0, new T.Color());
  mesh.instanceColor!.setUsage(T.DynamicDrawUsage);
  root.add(mesh);
  function attribute(name: string, size: number) {
    const data = new T.InstancedBufferAttribute(new Float32Array(capacity * size), size);
    shape.setAttribute(name, data);
    return data;
  }
  const finish = material.userData.workshop ? attribute("finish", 1) : undefined;
  const tunnel = material.userData.passage ? attribute("tunnel", 4) : undefined;
  const span = material.userData.passage ? attribute("span", 2) : undefined;
  const attributes = [mesh.instanceMatrix, mesh.instanceColor!, finish, tunnel, span];
  const origin = new T.Vector4();
  let length = 0,
    face = 0;

  const matrix = new T.Matrix4(),
    rotation = new T.Quaternion(),
    color = new T.Color();
  const size = new V(),
    center = new V(),
    x = new V(),
    z = new V(),
    y = new V();

  function place(p: Vec, w: number, h: number, d: number, rgb: number, q = identity, kind = defaultFinish) {
    if (w <= 0.0001 || h <= 0.0001 || d <= 0.0001 || mesh.count >= capacity) return;
    matrix.compose(p, q, size.set(w, h, d));
    mesh.setMatrixAt(mesh.count, matrix);
    mesh.setColorAt(mesh.count, color.setHex(rgb));
    finish?.setX(mesh.count, kind);
    tunnel?.setXYZW(mesh.count, origin.x, origin.y, origin.z, origin.w);
    span?.setXY(mesh.count, length, face);
    mesh.count++;
  }

  // Keep the upright face of every horizontal beam normal to the deck.
  function bar(a: Vec, b: Vec, h: number, d: number, rgb: number, kind = defaultFinish) {
    x.subVectors(b, a);
    const length = x.length();
    if (length < 0.0001) return;
    x.divideScalar(length);
    z.crossVectors(x, Math.abs(x.y) > 0.9999 ? axis : up).normalize();
    y.crossVectors(z, x);
    rotation.setFromRotationMatrix(matrix.makeBasis(x, y, z));
    place(center.lerpVectors(a, b, 0.5), length, h, d, rgb, rotation, kind);
  }

  return {
    place,
    bar,
    section(center: T.Vector4, gap: number, side: number) {
      origin.copy(center);
      length = gap;
      face = side;
    },
    begin() {
      mesh.count = 0;
    },
    finish() {
      mesh.visible = mesh.count > 0;
      if (!mesh.visible) return;
      for (const attr of attributes) {
        if (!attr) continue;
        attr.clearUpdateRanges();
        attr.addUpdateRange(0, mesh.count * attr.itemSize);
        attr.needsUpdate = true;
      }
    },
    dispose() {
      root.remove(mesh);
      mesh.dispose();
      material.dispose();
      shape.dispose();
    },
  };
}

// A soft halo needs no DOM canvas, image requests, or additional light source.
function halo(root: T.Group) {
  const n = 96,
    pixels = new Uint8Array(n * n * 4);
  for (let i = 0; i < n * n; i++) {
    const x = ((i % n) + 0.5) * (2 / n) - 1;
    const y = (Math.floor(i / n) + 0.5) * (2 / n) - 1;
    const r = Math.hypot(x, y);
    const core = Math.exp(-350 * r * r);
    const ray = Math.exp(-4 * r - 68 * Math.min(Math.abs(x), Math.abs(y)));
    const alpha = Math.min(1, core + 0.57 * ray + 0.64 * Math.max(0, 1 - r) ** 3);
    pixels.set([255, 104 + 151 * core, 41 + 214 * core, 255 * alpha], i * 4);
  }
  const map = new T.DataTexture(pixels, n, n);
  map.magFilter = map.minFilter = T.LinearFilter;
  map.needsUpdate = true;
  const mat = new T.SpriteMaterial({
    map,
    depthWrite: false,
    blending: T.AdditiveBlending,
    toneMapped: false,
  });
  const sprite = new T.Sprite(mat);
  sprite.name = "Torch light";
  root.add(sprite);
  return {
    show(position: Vec, width: number, intensity: number, rgb: number) {
      sprite.visible = true;
      sprite.position.copy(position);
      sprite.scale.set(width, width, 1);
      mat.color.setHex(rgb);
      mat.opacity = intensity;
    },
    hide() {
      sprite.visible = false;
    },
    dispose() {
      root.remove(sprite);
      mat.dispose();
      map.dispose();
    },
  };
}

// The pressure liner closes the seams between the rectangular floor
// leaves and the chamfered walls. Only its moving boundary is dynamic.
function liner(root: T.Group) {
  const pos = new T.BufferAttribute(new Float32Array(12 * 9), 3).setUsage(T.DynamicDrawUsage);
  const geometry = new T.BufferGeometry().setAttribute("position", pos);
  const material = new T.MeshStandardMaterial({
    color: 0x262426,
    metalness: 0.55,
    roughness: 0.62,
    side: T.DoubleSide,
  });
  const mesh = new T.Mesh(geometry, material);
  mesh.name = "Deck liner";
  mesh.frustumCulled = false;
  root.add(mesh);
  return {
    show(join: Vec, normal: Vec, corners: Vec[], length: number) {
      const side = (v: Vec) => join.dot(normal) - v.dot(normal) - length;
      let count = 0;
      function push(v: Vec) {
        pos.setXYZ(count++, v.x, -0.18, v.z);
      }
      for (let i = 1; i < corners.length; i++) {
        const a = corners[i - 1]!,
          b = corners[i]!;
        const x = side(a),
          y = side(b);
        if (x > 0 && y > 0) continue;
        push(join);
        push(x > 0 ? between(a, b, x / (x - y)) : a);
        push(y > 0 ? between(a, b, x / (x - y)) : b);
      }
      pos.needsUpdate = true;
      geometry.setDrawRange(0, count);
      geometry.computeVertexNormals();
      mesh.visible = true;
    },
    hide() {
      mesh.visible = false;
    },
    dispose() {
      root.remove(mesh);
      material.dispose();
      geometry.dispose();
    },
  };
}

export function palette(root: T.Group) {
  const finish = foundry();
  const solid = batch(root, "Trusses", new RoundedBoxGeometry(1, 1, 1, 1, 0.042), finish.metal(), 1536);
  const trim = batch(root, "Fastenings", new T.BoxGeometry(), finish.metal(), 3072);
  const pin = batch(root, "Rivets", new T.CylinderGeometry(0.5, 0.5, 1, 8), finish.metal(), 1024);
  const pipe = batch(
    root,
    "Hoses",
    new T.CylinderGeometry(0.5, 0.5, 1, 16).rotateZ(Math.PI / 2),
    finish.metal(),
    512,
  );
  const suit = suitRenderer(root, finish);
  const lamp = batch(root, "Arc", new T.BoxGeometry(), finish.metal(), 512, 5);
  const ghost = batch(
    root,
    "Survey",
    new T.BoxGeometry(),
    new T.MeshBasicMaterial({
      transparent: true,
      depthWrite: false,
      blending: T.AdditiveBlending,
      opacity: 0.79,
      depthTest: false,
      toneMapped: false,
    }),
    96,
  );
  const light = halo(root),
    skin = liner(root);
  const batches = [solid, trim, pin, pipe, lamp, ghost];
  return {
    solid,
    trim,
    pin,
    pipe,
    finishSurface: finish,
    suit,
    lamp,
    ghost,
    light,
    skin,
    begin() {
      finish.torch.w = 0;
      finish.worker.w = 0;
      suit.hide();
      light.hide();
      skin.hide();
      for (const b of batches) b.begin();
    },
    finish() {
      for (const b of batches) b.finish();
    },
    dispose() {
      suit.dispose();
      finish.dispose();
      light.dispose();
      skin.dispose();
      for (const b of batches) b.dispose();
    },
  };
}

export type Palette = ReturnType<typeof palette>;
