import * as T from "three";
import { describe, expect, test } from "vitest";
import { eraseProps, erasers, type Eraser } from "../../ui/web/bridge/erase";

const zone: Eraser = { room: 1, x: 1, y: 2, r: 0.1, z0: 0.9, z1: 1.1 };

// Triangle given in Blender coordinates (x, y, z up); stored as three (x, z, -y).
function mesh(owners: number[], triangles: [number, number, number][][]) {
  const positions: number[] = [];
  const colors: number[] = [];
  const indices: number[] = [];
  triangles.forEach((tri, t) => {
    for (const [x, y, z] of tri) {
      indices.push(positions.length / 3);
      positions.push(x, z, -y);
      colors.push(owners[t]! / 255, 0, 0, 1);
    }
  });
  const g = new T.BufferGeometry();
  g.setAttribute("position", new T.Float32BufferAttribute(positions, 3));
  g.setAttribute("color", new T.Float32BufferAttribute(colors, 4));
  g.setIndex(indices);
  return g;
}

describe("eraseProps", () => {
  test("removes only triangles inside the cylinder and keeps tables, walls and other rooms", () => {
    const g = mesh(
      [1, 1, 1, 1, 10],
      [
        [
          [1, 2, 1],
          [1.05, 2, 1],
          [1, 2.05, 1.05],
        ], // the cup
        [
          [1, 2, 1.08],
          [1.05, 2, 1.08],
          [1.115, 2, 1.115],
        ], // rim within the margin: still the cup
        [
          [0, 0, 0.94],
          [3, 0, 0.94],
          [0, 4, 0.94],
        ], // table top whose centre is not inside
        [
          [1, 2, 0.94],
          [1.4, 2, 0.94],
          [1, 2.4, 0.94],
        ], // centre outside though a corner is inside
        [
          [1, 2, 1],
          [1.05, 2, 1],
          [1, 2.05, 1.05],
        ], // same place, another room
      ],
    );
    const removed = eraseProps(g, new T.Matrix4(), [zone]);
    expect(removed).toBe(2);
    expect(g.getIndex()!.count).toBe(9);
  });

  test("keeps a triangle whose centre is inside but whose corner strays beyond the margin", () => {
    const g = mesh(
      [1],
      [
        [
          [1, 2, 1],
          [1.02, 2, 1],
          [1.28, 2, 1],
        ],
      ],
    );
    expect(eraseProps(g, new T.Matrix4(), [{ ...zone, r: 0.15 }])).toBe(0);
  });

  test("works in the mesh's own frame through its matrix", () => {
    const g = mesh(
      [1],
      [
        [
          [0, 0, 0],
          [0.05, 0, 0],
          [0, 0.05, 0.05],
        ],
      ],
    );
    // Shift +x1, +y2 (Blender) and +z1 up: three translation (1, 1, -2).
    const shift = new T.Matrix4().makeTranslation(1, 1, -2);
    expect(eraseProps(g, shift, [zone])).toBe(1);
  });

  test("an upward face on the floor (a coaster) stays, the underside and body go", () => {
    const g = mesh(
      [1, 1, 1],
      [
        [
          [1, 2, 0.9],
          [1.05, 2, 0.9],
          [1, 2.05, 0.9],
        ], // coaster top, facing up
        [
          [1, 2, 0.9],
          [1, 2.05, 0.9],
          [1.05, 2, 0.9],
        ], // underside, facing down
        [
          [1, 2, 1],
          [1.05, 2, 1],
          [1, 2.05, 1.05],
        ], // body
      ],
    );
    expect(eraseProps(g, new T.Matrix4(), [{ ...zone, z0: 0.8995 }])).toBe(2);
    expect(Array.from(g.getIndex()!.array)).toEqual([0, 1, 2]);
  });

  test("pending zones are not applied", () => {
    const g = mesh(
      [1],
      [
        [
          [1, 2, 1],
          [1.05, 2, 1],
          [1, 2.05, 1.05],
        ],
      ],
    );
    expect(
      eraseProps(g, new T.Matrix4(), [{ ...zone, pending: "baked hole" }]),
    ).toBe(0);
  });

  test("shipped data is sane", () => {
    expect(erasers.length).toBeGreaterThan(10);
    for (const e of erasers) {
      expect(e.r).toBeGreaterThan(0.05);
      expect(e.r).toBeLessThan(0.35);
      expect(e.z1).toBeGreaterThan(e.z0);
      expect([1, 10, 12]).toContain(e.room);
    }
  });
});
