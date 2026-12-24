import * as T from "three";
import { expect, test } from "vitest";
import { construction, connect, stage, type Bridge, type Site } from "../ui/web/scene";
import { layout } from "../ui/web/layout";

const site: Site = {
  room: { id: 17, x: -3.815, y: 7.326, w: 6.5, d: 4.214 },
  from: [0.165, 4.719],
  to: [0.165, 4.719],
  progress: null,
  reduced: false,
};

test("a built-in port supports preview, rewind and cleanup without changing the ship", () => {
  const ship = new T.Group();
  const cabin = new T.Group();
  ship.add(cabin);
  const action = construction(ship);
  action.update(site);
  const root = ship.children[1]!;
  expect(root.position.toArray()).toEqual([-3.815, 0, -7.326]);
  const sparks = root.getObjectByName("Arc") as T.InstancedMesh;
  const suit = root.getObjectByName("Suit") as T.InstancedMesh;
  expect(suit.visible).toBe(false);
  const welding = { ...site, progress: 0.58 };
  action.update(welding);
  const lit = sparks.count;
  const frame = () => Array.from(suit.instanceMatrix.array.slice(0, suit.count * 16));
  const pose = frame();
  expect(pose.length).toBeGreaterThan(0);
  expect(pose.every(Number.isFinite)).toBe(true);
  action.update({ ...welding, reduced: true });
  expect(sparks.count).toBeLessThan(lit);
  action.update({ ...welding, progress: 0.94 });
  action.update(welding);
  expect(frame()).toEqual(pose);
  action.update({ ...site, progress: 1 });
  expect(ship.children).toEqual([cabin]);
  action.update(site);
  action.update(null);
  expect(ship.children).toEqual([cabin]);
  action.dispose();
});

test("the caption keeps the pressure test separate from completion", () => {
  expect(stage(0.51,"ru")).toBe("Сварка ферм");
  expect(stage(0.998,"ru")).toBe("Проверка герметичности");
  expect(stage(1,"ru")).toBe("Отсек пристыкован");
});

test("a rotated custom placement keeps the real port and does not add a dogleg", () => {
  const turned: Site = {
    ...site,
    custom: true,
    room: { ...site.room, turn: 1, x: 5, y: 4, w: site.room.d, d: site.room.w },
    from: [5.3, 10.25],
    to: [5.3, 7.25],
  };
  const plan = layout(turned);
  expect(plan.link.length).toBeCloseTo(3);
  expect(plan.rails).toHaveLength(2);
  const group = new T.Group();
  const work = construction(group);
  work.update(turned);
  const root = group.children[0]!;
  const port = root.localToWorld(plan.join.clone());
  expect(port.x).toBeCloseTo(5.3);
  expect(port.z).toBeCloseTo(-7.25);
  work.update({ ...turned, from: turned.to, progress: 0.4 });
  const metal = root.getObjectByName("Trusses") as T.InstancedMesh;
  expect(metal.instanceMatrix.array.every(Number.isFinite)).toBe(true);
  work.dispose();
});

test("the deck and open arch stay clear, and opening the roof reuses their geometry", () => {
  const ship = new T.Group();
  const passage = connect(ship);
  for (const length of [0, 1, 2, 3, 5]) {
    const clear = new T.Box3(new T.Vector3(-0.1, 0.09, -0.625), new T.Vector3(length + 0.1, 1.94, 0.625));
    const joint: Bridge = { from: [0, 0], to: [length, 0], normal: [1, 0] };
    passage.update([joint], false);
    const deck = ship.getObjectByName("Passage deck plates") as T.InstancedMesh;
    const roof = ship.getObjectByName("Passage roof")!;
    const version = deck.instanceMatrix.version;
    let blocked = 0,
      floor = false,
      drawCalls = 0,
      maxWallY = -Infinity;
    ship.traverseVisible((o) => {
      if (!(o instanceof T.InstancedMesh)) return;
      drawCalls++;
      expect(o.count).toBeLessThan(o.instanceMatrix.count);
      const matrix = new T.Matrix4();
      o.geometry.computeBoundingBox();
      for (let i = 0; i < o.count; i++) {
        o.getMatrixAt(i, matrix);
        const bounds = o.geometry.boundingBox!.clone().applyMatrix4(matrix);
        if (bounds.intersectsBox(clear)) blocked++;
        if (o.name.startsWith("Passage walls")) maxWallY = Math.max(maxWallY, bounds.max.y);
        if (
          bounds.min.x < 0 &&
          bounds.max.x > length &&
          bounds.min.z < -0.625 &&
          bounds.max.z > 0.625 &&
          bounds.min.y < 0.01 &&
          bounds.max.y >= 0.04 &&
          bounds.max.y < 0.09
        )
          floor = true;
      }
    });
    expect(blocked).toBe(0);
    expect(floor).toBe(true);
    expect(roof.visible).toBe(true);
    expect(drawCalls).toBeLessThanOrEqual(12);
    // Wall structure stays flush under the octagonal roof cap without protruding fins.
    expect(maxWallY).toBeLessThanOrEqual(2.43);
    const walls = ship.getObjectByName("Passage walls plates") as T.InstancedMesh;
    const staticWalls = walls.instanceMatrix.version;
    for (const z of [-25, 0, 25]) {
      passage.update([{ ...joint }], true, { x: 10, z, opening: 1 });
      expect(roof.visible).toBe(false);
      expect(walls.visible).toBe(true);
      expect(deck.instanceMatrix.version).toBe(version);
      expect(walls.instanceMatrix.version).toBe(staticWalls);
    }
  }
  passage.update([], true);
  expect(ship.children).toHaveLength(0);
  passage.dispose();
});

test("staged construction keeps draw calls bounded, panels staggered, and capacities safe on large decks", () => {
  const ship = new T.Group();
  const work = construction(ship);
  const large: Site = {
    room: { id: 3, x: 0, y: 0, w: 12, d: 8 },
    custom: true,
    from: [10, 0],
    to: [6, 0],
    progress: 0.05,
    reduced: false,
  };
  const countKind = (mesh: T.InstancedMesh, target: number) => {
    const finish = mesh.geometry.getAttribute("finish") as T.InstancedBufferAttribute;
    let total = 0;
    for (let i = 0; i < mesh.count; i++) if (finish.getX(i) === target) total++;
    return total;
  };
  for (const p of [0.05, 0.22, 0.38, 0.56, 0.72, 0.85, 0.95]) {
    work.update({ ...large, progress: p }, { x: -20, z: 30, opening: 1 });
    const root = ship.getObjectByName("Orbital assembly")!;
    root.traverse((o) => {
      if (!(o instanceof T.InstancedMesh)) return;
      if (o.instanceMatrix.count > 1) expect(o.count).toBeLessThan(o.instanceMatrix.count);
      else expect(o.count).toBeLessThanOrEqual(o.instanceMatrix.count);
      expect(o.instanceMatrix.array.slice(0, o.count * 16).every(Number.isFinite)).toBe(true);
    });
  }
  work.update({ ...large, progress: 0.36 }, { x: -20, z: 30, opening: 1 });
  const trim = ship.getObjectByName("Fastenings") as T.InstancedMesh;
  expect(countKind(trim, 8)).toBe(0);
  expect(countKind(trim, 6)).toBeGreaterThan(0);

  work.update({ ...large, progress: 0.76 }, { x: -20, z: 30, opening: 1 });
  expect(countKind(trim, 8)).toBeGreaterThan(0);
  expect(countKind(trim, 11)).toBeGreaterThan(0);

  work.update({ ...large, progress: 1 });
  expect(ship.children).toHaveLength(0);
  work.dispose();
});

test("simultaneous connections cut every frame without adding a post across any opening", () => {
  const model = layout({
    ...site,
    custom: true,
    room: { id: 7, x: 0, y: 0, w: 7, d: 4 },
    from: [6.5, 0],
    to: [3.5, 0],
    additional: [
      { from: [-3.5, 0], to: [-3.5, 0], normal: [1, 0] },
      { from: [0, -5], to: [0, -2], normal: [0, 1] },
    ],
  });
  expect(model.bridges).toHaveLength(3);
  for (const door of model.doors) {
    const nearest = Math.min(
      ...model.girders.map((g) =>
        new T.Line3(g.a, g.b).closestPointToPoint(door.join, true, new T.Vector3()).distanceTo(door.join),
      ),
    );
    expect(nearest).toBeCloseTo(0.748);
  }
});
