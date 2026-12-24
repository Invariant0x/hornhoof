import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import type { LifeItem, LifeItemKind, LifeItemState } from "@contract";
import type { ItemPlace } from "./watch";

// Every household item is a small mesh of its own. Origin: centre of the
// base, +Y up, handles towards +X. Dimensions are in metres.
const { PI } = Math;
const palette: Record<LifeItemKind, number> = {
  mug: 0xe5d6bf,
  plate: 0xd9d4c8,
  bowl: 0xaca79e,
  kettle: 0xd6dadd,
  book: 0x6a4a3a,
  tablet: 0x21353f,
  // Between the worn-canvas duvet (837264) and the rug-red foot cushion (613125) of the bunks.
  blanket: 0x94644c,
  toolkit: 0xc4742c,
  flask: 0x6f8fa0,
};
const materials = new Map<string, T.MeshStandardMaterial>();
function paint(color: number, state: LifeItemState, roughness = 0.6, metalness = 0) {
  // A dirty piece is dulled and greyed; one in use glows faintly warm.
  const key = [color, state, roughness, metalness].join("/");
  let m = materials.get(key);
  if (!m) {
    const c = new T.Color(color);
    if (state === "dirty") c.lerp(new T.Color(0x5a5146), 0.38);
    m = new T.MeshStandardMaterial({
      color: c,
      roughness: state === "dirty" ? Math.min(1, roughness + 0.3) : roughness,
      metalness: state === "dirty" ? metalness * 0.5 : metalness,
      emissive: state === "in-use" ? 0x3a2410 : 0x000000,
    });
    materials.set(key, m);
  }
  return m;
}
const drink = new T.MeshStandardMaterial({ color: 0x24140c, roughness: 0.15 });
const stain = new T.MeshStandardMaterial({ color: 0x4a3524, roughness: 0.9 });
const food = new T.MeshStandardMaterial({ color: 0x9d5426, roughness: 0.8 });
const geometries = new Map<string, T.BufferGeometry>();
function geometry(key: string, make: () => T.BufferGeometry) {
  let g = geometries.get(key);
  if (!g) geometries.set(key, (g = make()));
  return g;
}
const lathe = (key: string, profile: [number, number][], segments = 24) =>
  geometry(key, () => new T.LatheGeometry(profile.map(([r, y]) => new T.Vector2(r, y)), segments));
const box = (w: number, h: number, d: number) =>
  geometry(`box${w}/${h}/${d}`, () => new T.BoxGeometry(w, h, d).translate(0, h / 2, 0));
// A soft-cornered slab lying flat, base at y = 0.
const plaid = (key: string, w: number, d: number) =>
  geometry(`plaid/${key}`, () => {
    const r = 0.04,
      x = w / 2,
      z = d / 2;
    const shape = new T.Shape();
    shape.moveTo(-x + r, -z);
    shape.lineTo(x - r, -z);
    shape.absarc(x - r, -z + r, r, -PI / 2, 0, false);
    shape.lineTo(x, z - r);
    shape.absarc(x - r, z - r, r, 0, PI / 2, false);
    shape.lineTo(-x + r, z);
    shape.absarc(-x + r, z - r, r, PI / 2, PI, false);
    shape.lineTo(-x, -z + r);
    shape.absarc(-x + r, -z + r, r, PI, PI * 1.5, false);
    const slab = new T.ExtrudeGeometry(shape, {
      depth: 0.02,
      bevelEnabled: true,
      bevelThickness: 0.01,
      bevelSize: 0.01,
      bevelSegments: 3,
      curveSegments: 6,
    });
    slab.rotateX(-PI / 2);
    slab.translate(0, 0.01, 0);
    return slab;
  });
const cylinder = (r: number, h: number, n = 20) =>
  geometry(`cyl${r}/${h}`, () => new T.CylinderGeometry(r, r, h, n).translate(0, h / 2, 0));

function put(parent: T.Object3D, g: T.BufferGeometry, m: T.Material, x = 0, y = 0, z = 0) {
  const mesh = new T.Mesh(g, m);
  mesh.position.set(x, y, z);
  mesh.castShadow = true;
  parent.add(mesh);
  return mesh;
}

export function build(kind: LifeItemKind, state: LifeItemState, display?: T.Texture) {
  const g = new T.Group();
  const body = (color: number, roughness = 0.6, metalness = 0) => paint(color, state, roughness, metalness);
  switch (kind) {
    case "mug": {
      put(g, lathe("mug", [[0, 0], [0.036, 0], [0.043, 0.006], [0.046, 0.09], [0.042, 0.09], [0.038, 0.008], [0, 0.008]]), body(palette.mug, 0.4));
      const handle = put(g, geometry("mug-handle", () => new T.TorusGeometry(0.024, 0.0055, 8, 16, PI)), body(palette.mug, 0.4), 0.045, 0.048, 0);
      handle.rotation.z = -PI / 2;
      // A full cup shows dark liquid; a dirty one shows a ring of residue.
      if (state === "full" || state === "in-use")
        put(g, geometry("mug-fill", () => new T.CircleGeometry(0.039, 20).rotateX(-PI / 2)), drink, 0, 0.078, 0);
      else if (state === "dirty")
        put(g, geometry("mug-stain", () => new T.CircleGeometry(0.036, 20).rotateX(-PI / 2)), stain, 0, 0.012, 0);
      break;
    }
    case "plate": {
      put(g, lathe("plate", [[0, 0], [0.07, 0], [0.11, 0.016], [0.105, 0.02], [0.065, 0.006], [0, 0.006]], 28), body(palette.plate, 0.35));
      if (state === "full") put(g, cylinder(0.06, 0.012), food, 0, 0.008, 0);
      else if (state === "dirty") put(g, cylinder(0.05, 0.003), stain, 0.01, 0.008, 0);
      break;
    }
    case "bowl": {
      put(g, lathe("bowl", [[0, 0], [0.04, 0], [0.085, 0.032], [0.09, 0.056], [0.084, 0.056], [0.078, 0.034], [0.038, 0.008], [0, 0.008]], 28), body(palette.bowl, 0.5));
      if (state === "full") put(g, cylinder(0.078, 0.004), food, 0, 0.046, 0);
      else if (state === "dirty") put(g, cylinder(0.04, 0.003), stain, 0, 0.01, 0);
      break;
    }
    case "kettle": {
      put(g, cylinder(0.1, 0.13), body(palette.kettle, 0.35, 0.2));
      put(g, cylinder(0.05, 0.03), body(0xa9aeb2, 0.4, 0.2), 0, 0.13, 0);
      put(g, box(0.1, 0.02, 0.02), body(palette.kettle, 0.35, 0.2), 0.13, 0.09, 0).rotation.z = 0.45;
      const handle = put(g, geometry("kettle-handle", () => new T.TorusGeometry(0.07, 0.008, 8, 20, PI)), body(0x2a2623), 0, 0.12, 0);
      handle.rotation.y = PI / 2;
      if (state === "full" || state === "in-use") put(g, cylinder(0.012, 0.012), body(0xff9a4a), -0.04, 0.16, 0);
      break;
    }
    case "book": {
      // Two boards around a narrower block of paper. The spine is the
      // only edge that closes over the pages when seen from the side.
      const cover = body(palette.book, 0.76);
      put(g, box(0.15, 0.003, 0.21), cover);
      put(g, box(0.15, 0.003, 0.21), cover, 0, 0.025, 0);
      put(g, box(0.007, 0.024, 0.21), cover, -0.0715, 0.002, 0);
      put(g, box(0.138, 0.022, 0.201), body(0xdbcaab, 0.9), 0.001, 0.003, 0);
      put(g, box(0.009, 0.001, 0.21), body(0x362621), 0.044, 0.028, 0);
      put(g, box(0.072, 0.001, 0.024), body(0xab854c, 0.46, 0.37), -0.013, 0.028, -0.044);
      break;
    }
    case "tablet": {
      const casework = geometry("tablet-shell", () =>
        new RoundedBoxGeometry(0.17, 0.01, 0.24, 2, 0.004).translate(0, 0.005, 0),
      );
      put(g, casework, body(palette.tablet, 0.3));
      const screen = put(g, box(0.15, 0.002, 0.22), new T.MeshBasicMaterial({
        color: state === "in-use" ? 0xc9e6ff : 0x10181c,
        map: state === "in-use" && display ? display : null,
      }), 0, 0.01, 0);
      screen.castShadow = false;
      break;
    }
    case "blanket": {
      // Folded twice, like a plaid left on a made bed: three soft layers
      // with rounded edges, each a little off the one below, and two stripes.
      const cloth = body(palette.blanket, 0.96);
      put(g, plaid("bottom", 0.4, 0.28), cloth);
      const middle = put(g, plaid("middle", 0.38, 0.265), body(0x8a5c46, 0.96), 0, 0.034, 0);
      middle.rotation.y = 0.03;
      const top = put(g, plaid("top", 0.355, 0.25), cloth, 0.004, 0.066, 0.002);
      top.rotation.y = -0.022;
      const stripe = body(0x5a3328, 0.96);
      for (const x of [-0.115, -0.088, 0.088, 0.115]) put(g, box(0.012, 0.004, 0.246), stripe, x + 0.004, 0.106, 0.002);
      break;
    }
    case "toolkit": {
      put(g, box(0.3, 0.1, 0.15), body(palette.toolkit, 0.5));
      put(g, box(0.14, 0.02, 0.02), body(0x2a2623), 0, 0.1, 0);
      put(g, box(0.02, 0.015, 0.152), body(0x2a2623), 0, 0.055, 0);
      break;
    }
    case "flask": {
      put(g, cylinder(0.04, 0.19), body(palette.flask, 0.35, 0.2));
      put(g, cylinder(0.034, 0.04), body(0xba8650, 0.5), 0, 0.19, 0);
      if (state === "dirty") put(g, cylinder(0.041, 0.01), stain, 0, 0.04, 0);
      break;
    }
  }
  return g;
}
/** Origin of the carried item relative to the bone it hangs on. */
export const gripOffset: Partial<Record<LifeItemKind, number>> = { mug: -0.064, plate: -0.02, bowl: -0.044 };

export type Held = { mode: "tea" | "bowl" | "support" | "hand"; matrix: T.Matrix4 };
type Entry = { group: T.Group; state: LifeItemState; kind: LifeItemKind };

export class Items {
  private readonly entries = new Map<string, Entry>();
  private readonly root = new T.Group();
  private readonly point = new T.Vector3();
  private readonly turn = new T.Quaternion();
  private readonly unit = new T.Vector3(1, 1, 1);
  constructor(parent: T.Object3D, private readonly display?: T.Texture) {
    this.root.name = "life-items";
    this.root.visible = false;
    parent.add(this.root);
  }
  private entry(item: LifeItem) {
    let e = this.entries.get(item.id);
    if (e && (e.state !== item.state || e.kind !== item.kind)) {
      this.root.remove(e.group);
      e = undefined;
    }
    if (!e) {
      const group = new T.Group();
      group.name = "item:" + item.id;
      group.add(build(item.kind, item.state, this.display));
      this.root.add(group);
      e = { group, state: item.state, kind: item.kind };
      this.entries.set(item.id, e);
    }
    return e;
  }
  /** Names of the items drawn this frame, for inspection. */
  get drawn() {
    return [...this.entries].filter(([, e]) => e.group.visible).map(([id]) => id);
  }
  group(id: string) {
    return this.entries.get(id)?.group;
  }
  update(places: readonly ItemPlace[], held: (person: string) => Held | undefined) {
    const seen = new Set<string>();
    for (const place of places) {
      const { item } = place;
      const e = this.entry(item);
      const g = e.group;
      const inner = g.children[0]!;
      inner.rotation.set(0, 0, 0);
      inner.position.set(0, 0, 0);
      if ("at" in place) {
        g.position.set(place.at.x, place.at.y, place.at.z);
        g.quaternion.setFromAxisAngle(T.Object3D.DEFAULT_UP, place.at.yaw);
        g.visible = true;
      } else {
        const h = held(place.hand);
        g.visible = !!h;
        if (!h) continue;
        h.matrix.decompose(this.point, this.turn, this.unit.set(1, 1, 1));
        g.position.copy(this.point);
        g.quaternion.copy(this.turn);
        if (h.mode === "hand") inner.position.y = -0.04;
        else if (h.mode !== "support") {
          inner.position.y = gripOffset[item.kind] ?? 0;
          // The built-in cup keeps its handle along +Z of its bone.
          inner.rotation.y = -PI / 2;
        }
      }
      seen.add(item.id);
    }
    for (const [id, e] of this.entries) if (!seen.has(id)) e.group.visible = false;
    this.root.visible = seen.size > 0;
  }
}
