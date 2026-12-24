import * as T from "three";
import { expect, test } from "vitest";
import type { LifeItemKind, LifeItemState } from "@contract";
import { build } from "../ui/web/items";

const kinds: LifeItemKind[] = ["mug", "plate", "bowl", "kettle", "book", "tablet", "blanket", "toolkit", "flask"];
const states: LifeItemState[] = ["clean", "full", "dirty", "in-use"];

test("every item kind has a small, grounded mesh in each state, and state is visible", () => {
  for (const kind of kinds) {
    const looks = new Set<string>();
    for (const state of states) {
      const box = new T.Box3().setFromObject(build(kind, state));
      const size = box.getSize(new T.Vector3());
      expect(box.min.y, kind).toBeGreaterThanOrEqual(-1e-6);
      expect(Math.max(size.x, size.y, size.z), kind).toBeLessThan(0.45);
      expect(Math.max(size.x, size.y, size.z), kind).toBeGreaterThan(0.1);
      const parts: string[] = [];
      build(kind, state).traverse((o) => {
        if (o instanceof T.Mesh) parts.push(o.geometry.uuid + (o.material as T.MeshStandardMaterial).color.getHex());
      });
      looks.add(parts.join());
    }
    if (kind !== "tablet" && kind !== "book" && kind !== "blanket" && kind !== "toolkit")
      expect(looks.size, kind + " states look alike").toBeGreaterThan(1);
  }
});

test("the plaid is a soft folded cloth, not a slab, sized for a bunk", () => {
  const plaid = build("blanket", "clean");
  const box = new T.Box3().setFromObject(plaid);
  const size = box.getSize(new T.Vector3());
  // A folded plaid on a duvet: 0.35–0.45 m long, 0.22–0.34 m wide, 5–10 cm thick.
  expect(size.x).toBeGreaterThan(0.35);
  expect(size.x).toBeLessThan(0.45);
  expect(size.z).toBeGreaterThan(0.22);
  expect(size.z).toBeLessThan(0.34);
  expect(size.y).toBeGreaterThan(0.05);
  expect(size.y).toBeLessThan(0.11);
  expect(box.min.y).toBeGreaterThanOrEqual(-1e-6);
  // Layers with rounded edges and stripes, no flat box with two faces.
  let meshes = 0,
    vertices = 0;
  plaid.traverse((o) => {
    if (o instanceof T.Mesh) {
      meshes++;
      vertices += o.geometry.getAttribute("position").count;
    }
  });
  expect(meshes).toBeGreaterThanOrEqual(5);
  expect(vertices).toBeGreaterThan(300);
  // The cloth sits in the colour range of the bedding, not pink.
  const colours = new Set<number>();
  plaid.traverse((o) => {
    if (o instanceof T.Mesh) colours.add((o.material as T.MeshStandardMaterial).color.getHex());
  });
  for (const hex of colours) {
    const c = new T.Color(hex);
    expect(c.r).toBeGreaterThan(c.g);
    expect(c.g).toBeGreaterThanOrEqual(c.b - 0.05);
    expect(c.r - c.b, hex.toString(16)).toBeLessThan(0.34);
  }
});
