import * as T from "three";
import { expect, test, vi } from "vitest";
import { people } from "../ui/web/crew";
import type { Room } from "../ui/web/placement";

// Exercise the real skeleton without a browser, GPU or texture rasterization.
vi.mock("../ui/web/parts", async (original) => ({
  ...(await original<typeof import("../ui/web/parts")>()),
  texture: () => new T.Texture(),
}));

test("a lone captain can add a named colleague who sits and works on the assigned task", () => {
  const team = people(new T.Group(), { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  team.configure(new Set([1]), { rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 }], links: [] });
  team.advance(0, false, "offline");
  expect([...team.actors.keys()]).toEqual(["captain"]);
  expect(team.report()[0]).toMatchObject({ name: "Captain", room: "Pilot cabin", working: false });
  const roster = new Set(["captain", "operator"]);
  const work = new Set(["operator"]);
  function advance(t: number, name: string, portrait = 42) {
    team.advance(t, false, "work", work, roster, {
      operator: { name, portrait, gender: "male", skin: 0x865240 },
    });
  }
  advance(1, "Alex");
  expect(team.command("operator", { type: "post", roomId: 1 })).toBe(true);
  advance(36, "Alex");
  const actor = team.actors.get("operator")!;
  const seat = team.seats().find((c) => c.occupiedBy === "operator")!;
  expect(actor.position.x).toBeCloseTo(seat.x);
  expect(actor.position.z).toBeCloseTo(seat.z);
  expect(actor.getObjectByName("pelvis")!.getWorldPosition(new T.Vector3()).y).toBeCloseTo(0.61);
  expect(team.report().find((p) => p.id === "operator")).toMatchObject({
    name: "Alex",
    action: "Working at a desk",
    working: true,
  });
  expect(team.report("pt-BR").find((p) => p.id === "operator")!.action).toBe("Trabalhando à mesa");
  const hand = actor.getObjectByName("hand1")!;
  const last = hand.position.clone();
  advance(36.43, "Alex D.");
  expect(hand.position.distanceTo(last)).toBeGreaterThan(0.005);
  expect(team.actors.get("operator")).toBe(actor);
  advance(36.43, "Alex D.", 49);
  expect(actor.parent).toBeNull();
  expect(team.actors.get("operator")).not.toBe(actor);
  expect(team.seats().find((c) => c.occupiedBy === "operator")!.id).toBe(seat.id);
});

test("turning away from the helm, crossing a door and sitting keeps the planted foot in place", () => {
  const team = people(new T.Group(), { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  team.configure(new Set([1, 10]), {
    rooms: [
      { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 },
      { id: 10, x: -5.28, y: -2.47, w: 7.08, d: 5.31 },
    ],
    links: [{ a: 1, b: 10, start: [-1.741, -0.551], end: [-1.741, -0.551], builtIn: true }],
  });
  team.advance(0, false, "offline");
  const actor = team.actors.get("captain")!;
  expect(team.command("captain", { type: "sit", seat: "cupEast" })).toBe(true);
  const feet = [-1, 1].map((sign) => actor.getObjectByName("ankle" + sign)!);
  const previous = feet.map((foot) => foot.getWorldPosition(new T.Vector3()));
  let minimum = Infinity,
    slip = 0,
    strides = 0,
    extension = 0;
  for (let tick = 1; tick <= 570; tick++) {
    team.advance(tick / 30, false, "offline");
    const pose = team.report()[0]!;
    const current = feet.map((foot) => foot.getWorldPosition(new T.Vector3()));
    minimum = Math.min(minimum, current[0]!.distanceTo(current[1]!));
    const movement = current.map((p, i) => p.distanceTo(previous[i]!));
    if (pose.action === "Going to a seat" && Math.max(...movement) > 0.036) {
      strides++;
      // Heel roll pivots around the toe; the ankle itself moves a few mm.
      slip = Math.max(slip, Math.min(...movement));
    }
    if (pose.action === "Sitting down" || pose.action === "Getting up") {
      for (const joint of ["hip1", "hip-1", "knee1", "knee-1"])
        extension = Math.max(extension, actor.getObjectByName(joint)!.scale.y);
    }
    current.forEach((p, i) => previous[i]!.copy(p));
  }
  expect(strides).toBeGreaterThan(100);
  expect(minimum).toBeGreaterThan(0.17);
  expect(slip).toBeLessThan(0.012);
  expect(extension).toBeCloseTo(1, 2);
  expect(team.report()[0]!.action).toBe("Having tea at the table");
});

test("rotating a room carries the actual actor, hands, blankets and steam with it", () => {
  const scene = new T.Group();
  const team = people(scene, { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  const pilot = { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 };
  const sets = [
    [10, -5.28, -2.47, 7.08, 5.31, "tech", "idle", 60],
    [10, -5.28, -2.47, 7.08, 5.31, "diner", "idle", 60],
    [11, 4.79, 13.21, 7.18, 4.95, "cook", "work", 60],
    [12, -2.975, 13.21, 7.18, 4.95, "diner", "idle", 60],
    [13, 5.5515, 5.065, 6.103, 4.342, "botanist", "work", 60],
    [17, -3.815, 7.326, 6.5, 4.214, "engineer", "work", 60],
    [25, -26.82, 13.21, 7.18, 4.95, "mira", "idle", 3800],
    [3, -16.45, 1.92, 10.83, 12.48, "mira", "work", 90],
  ] as const;
  for (const [id, x, y, w, d, role, duty, time] of sets) {
    const source = { x, y, w, d };
    const render = (room: Room) => {
      const roster = new Set([role]);
      const active = new Set([1, id]);
      const end: [number, number] = [room.x + room.w / 2, room.y];
      team.configure(active, {
        rooms: [pilot, room],
        links: [{ a: 1, b: id, custom: true, start: [-1.741, -0.551], end }],
      });
      if (id === 3) {
        team.advance(0, false, duty, roster, roster);
        expect(team.command(role, { type: "post", roomId: id })).toBe(true);
      }
      team.advance(time, false, duty, roster, roster);
      const actor = team.actors.get(role)!;
      scene.updateMatrixWorld(true);
      const objects = [
        actor,
        actor.getObjectByName("hand1")!,
        actor.getObjectByName("hand-1")!,
        ...scene.children.filter((c) => c.visible && c !== actor),
      ];
      return objects.map((o) => o.matrixWorld.clone());
    };
    const reference = render({ id, ...source });
    for (const turn of [1, 2, 3]) {
      const room = { id, source, turn, x: -8, y: -6, w: turn % 2 ? d : w, d: turn % 2 ? w : d };
      const after = render(room);
      const transform = new T.Matrix4()
        .makeTranslation(room.x, 0, -room.y)
        .multiply(new T.Matrix4().makeRotationY((turn * Math.PI) / 2))
        .multiply(new T.Matrix4().makeTranslation(-x, 0, y));
      expect(after.length).toBe(reference.length);
      for (const [index, original] of reference.entries()) {
        const expected = transform.clone().multiply(original).elements;
        const error = Math.max(...expected.map((v, i) => Math.abs(after[index]!.elements[i]! - v)));
        expect(error, "room " + id + ", turn " + turn + ", object " + index).toBeLessThan(1e-6);
      }
    }
  }
});

test("an explicit seat follows a rotated cabin and disappears with the table refit", () => {
  const scene = new T.Group();
  const team = people(scene, { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  const room = {
    id: 10,
    x: 4.546,
    y: -8.179,
    w: 5.31,
    d: 7.08,
    turn: 1,
    source: { x: -5.28, y: -2.47, w: 7.08, d: 5.31 },
  };
  const rooms = [
    { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 },
    room,
    { id: 12, x: -2.975, y: 13.21, w: 7.18, d: 4.95 },
  ];
  const links = [
    {
      a: 1,
      b: 10,
      custom: true,
      start: [2.627, -4.64] as [number, number],
      end: [2.627, -4.64] as [number, number],
    },
  ];
  team.configure(new Set([1, 10]), { rooms, links });
  team.advance(0, false);
  const seat = team.seats().find((c) => c.id === "cup")!;
  expect(seat.x).toBeCloseTo(4.193);
  expect(seat.z).toBeCloseTo(7.945);
  expect(team.command("tech", { type: "sit", seat: "cup" })).toBe(true);
  team.advance(40, false);
  const actor = team.actors.get("tech")!;
  expect(actor.position.x).toBeCloseTo(seat.x);
  expect(actor.position.z).toBeCloseTo(seat.z);
  expect(Math.cos(actor.rotation.y)).toBeCloseTo(1);
  team.configure(new Set([1, 10, 12]), {
    rooms,
    links: [...links, { a: 1, b: 12, custom: true, start: [0.884, 0.19], end: [-2.7, 10.735] }],
  });
  expect(team.seats().some((c) => c.id === "cup" || c.id === "tea")).toBe(false);
  expect(team.seats().filter((c) => c.id.startsWith("mess"))).toHaveLength(4);
  expect(team.command("tech", { type: "sit", seat: "cup" })).toBe(false);
});

test("Дамир reaches cupEast through the occupied two-room cabin, sits and freezes with the clock", () => {
  const team = people(new T.Group(), { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  const crew = new Set(["mira", "tech", "diner", "cook", "botanist", "engineer"]);
  team.configure(new Set([1, 10]), {
    rooms: [
      { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 },
      { id: 10, x: -5.2805, y: -2.47, w: 7.079, d: 5.31 },
    ],
    links: [{ a: 1, b: 10, start: [-1.741, -0.551], end: [-1.741, -0.551], builtIn: true }],
  });
  const advance = (seconds: number) => team.advance(seconds, false, "idle", undefined, crew);
  advance(0);
  advance(2);
  expect(team.command("engineer", { type: "sit", seat: "cupEast" })).toBe(true);
  const engineer = team.actors.get("engineer")!;
  let clearance = Infinity;
  for (let tick = 21; tick <= 120; tick++) {
    advance(tick / 10);
    const hips = [...team.actors.values()].map((actor) =>
      actor.getObjectByName("pelvis")!.getWorldPosition(new T.Vector3()),
    );
    for (let i = 1; i < hips.length; i++)
      for (let j = 0; j < i; j++) clearance = Math.min(clearance, hips[i]!.distanceTo(hips[j]!));
  }
  expect(clearance).toBeGreaterThan(0.46);
  const seat = team.seats().find((s) => s.id === "cupEast")!;
  expect(seat.occupiedBy).toBe("engineer");
  expect(engineer.position.x).toBeCloseTo(seat.x);
  expect(engineer.position.z).toBeCloseTo(seat.z);
  expect(team.report("ru").find((p) => p.id === "engineer")?.action).toContain("Сидит");
  const hand = engineer.getObjectByName("hand1")!;
  const atRest = hand.getWorldPosition(new T.Vector3());
  advance(12);
  expect(hand.getWorldPosition(new T.Vector3()).distanceTo(atRest)).toBeLessThan(1e-8);
});

test("a hire keeps their own selectable rig and seat across directory changes", () => {
  const team = people(new T.Group(), { lamp: () => new T.PointLight(), glow: () => new T.Sprite() });
  const pilot = { id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 };
  team.configure(new Set([1]), { rooms: [pilot], links: [] });
  const hire = "employee-42";
  const advance = (time: number, roster: string[]) =>
    team.advance(time, false, "work", new Set([hire]), new Set(roster));
  advance(0, ["tech", hire]);
  const actor = team.actors.get(hire);
  expect(actor).toBeDefined();
  expect(team.report().find((p) => p.id === hire)).toMatchObject({ name: hire, working: true });
  expect(team.command(hire, { type: "sit", seat: "tea" })).toBe(true);
  advance(18, ["tech", hire]);
  expect(team.seats().find((s) => s.id === "tea")?.occupiedBy).toBe(hire);
  advance(19, ["mira", hire, "tech"]);
  expect(team.actors.get(hire)).toBe(actor);
  expect(team.actors.get("mira")).not.toBe(actor);
  expect(team.seats().find((s) => s.id === "tea")?.occupiedBy).toBe(hire);
  expect(team.command(hire, { type: "move", x: 1.253, z: 3.28 })).toBe(true);
  advance(38, [hire, "tech", "mira"]);
  expect(team.report("ru").find((p) => p.id === hire)?.action).toBe("Ждёт приказа");
  expect(team.actors.get(hire)).toBe(actor);
  team.remove(hire);
  advance(39, ["mira", hire]);
  expect(team.actors.has(hire)).toBe(false);
  expect(team.command(hire, { type: "resume" })).toBe(false);
});
