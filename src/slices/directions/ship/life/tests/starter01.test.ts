import * as T from "three";
import { expect, test, vi } from "vitest";
import type { LifePerson, LifeSnapshot, LifeSurface } from "@contract";
import { people } from "../ui/web/crew";
import { Routes, type Layout } from "../ui/web/routes";
import { starterStops } from "../ui/web/starter01";
import { Watch } from "../ui/web/watch";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
  texture: () => new T.Texture(),
}));

const ids = new Set([1]);
const layout: Layout = {
  starter01: true,
  rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 12, d: 4.8 }],
  links: [],
};
const solo = new Set(["operator"]);
const table: LifeSurface = {
  id: "01-pilot-table",
  room: 1,
  kind: "table",
  furniture: 2,
  slots: [
    [4.37, -2.414, 0.9465],
    [4.642, -2.656, 0.9465],
    [5.074, -2.472, 0.9465],
    [4.922, -2.255, 0.943],
  ],
  approach: [6.14, -2.395],
  seats: ["tea", "break"],
};
const sink: LifeSurface = {
  id: "01-sink",
  room: 1,
  kind: "sink",
  slots: [[3.52, -0.734, 0.89]],
  approach: [3.61, -1.5],
  seats: [],
};
function person(
  id: string,
  activity: LifePerson["activity"],
  surface: string,
  seat?: string,
): LifePerson {
  return {
    id,
    name: id,
    room: 1,
    activity,
    motive: "",
    traits: {
      patience: 3,
      tidiness: 3,
      sociability: 3,
      chronotype: "even",
      drink: "tea",
      habits: [],
    },
    needs: { energy: 1, nourishment: 1, social: 1, comfort: 1 },
    step: { room: 1, kind: "use", since: 0, until: 300, seat, surface },
  };
}
function life(people: LifePerson[]): LifeSnapshot {
  return {
    revision: 1,
    seconds: 0,
    paused: false,
    initiative: true,
    people,
    items: [],
    surfaces: [table, sink],
    events: [],
    initiatives: [],
    goods: { tea: 1, cocoa: 1, rations: 1, reserve: 1, order: 1 },
  };
}

function crew() {
  const team = people(new T.Group(), {
    lamp: () => new T.PointLight(),
    glow: () => new T.Sprite(),
  });
  team.configure(ids, layout);
  return team;
}

test("only the explicit starter layout replaces the two old dining seats with one stool", () => {
  const watch = new Watch(ids, layout);
  watch.advance(0, "idle", undefined, solo);
  expect(watch.seats().map((s) => s.id)).toEqual(["helm", "tea"]);
  expect(watch.seats()[0]?.x).toBeCloseTo(7.8245, 5);
  expect(watch.seats()[0]).toMatchObject({ y: 0.456, z: 2.37, occupiedBy: "operator" });
  expect(watch.command("operator", { type: "sit", seat: "break" })).toBe(true);
  expect(watch.seats()[1]?.occupiedBy).toEqual("operator");
  watch.advance(22, "idle", undefined, solo);
  expect(watch.poses()[0]?.site).toBe("tea");
  for (const starter01 of [false, undefined]) {
    const old = new Watch(ids, { ...layout, starter01 });
    expect(old.seats().map((s) => s.id)).toEqual(["helm", "tea", "break"]);
  }
});

test("walking paths and projected commands avoid the table, archive, suit and other hard stops", () => {
  const routes = new Routes(ids, layout);
  const targets = Object.keys(starterStops);
  for (const [x, z] of [
    [2.34, 0.98],
    [6.4, 3.93],
    [1.78, 3.96],
    [0, 0.82],
    [8.95, 2.37],
  ] as const)
    targets.push(routes.closest(x, z)!);
  expect(targets.every((id) => routes.has(id))).toBe(true);
  let min = Infinity;
  const footprints = [
    [-1.15, 1.16, 1.27],
    [1.16, 2.83, 1.32],
    [2.2, 2.58, 1.66],
    [5.57, 7.7, 1.13],
    [7.32, 8.26, 2.8],
  ] as const;
  for (const id of targets) {
    for (const next of targets) {
      const path = routes.walkPath(routes.path(id, next), 0);
      if (!path.length) throw Error(id + " to " + next);
      for (const [i, point] of path.entries()) {
        const end = path[i + 1] ?? point;
        if (point.floor) throw Error("off deck");
        for (let j = 0; j <= 40; j++) {
          const x = point.x + ((end.x - point.x) * j) / 40,
            z = point.z + ((end.z - point.z) * j) / 40;
          if (x < -1.14 || x > 8.09 || z < 0.56 || z > 4.17) throw Error("beyond bulkhead");
          for (const [lo, hi, edge] of footprints) {
            const dx = Math.max(0, lo - x, x - hi);
            const dz = lo > 7 ? Math.max(0, z - edge, 1.94 - z) : Math.max(0, z - edge);
            min = Math.min(min, Math.hypot(dx, dz));
          }
          for (const [lo, hi, edge] of [
            [-1.15, 0.62, 3.43],
            [0.84, 2.73, 3.52],
            [5.57, 7.7, 3.42],
          ] as const)
            min = Math.min(min, Math.hypot(Math.max(0, lo - x, x - hi), Math.max(0, edge - z)));
        }
      }
    }
  }
  expect(min).toBeGreaterThan(0.243);
});

function seatedBounds(actor: T.Group) {
  actor.updateMatrixWorld(true);
  const mesh = actor.children.find((child) => child instanceof T.SkinnedMesh) as T.SkinnedMesh;
  const pos = mesh.geometry.getAttribute("position"),
    bones = mesh.geometry.getAttribute("skinIndex");
  const v = new T.Vector3();
  let low = Infinity,
    high = -Infinity,
    cushion = Infinity,
    underDrawer = -Infinity;
  for (let i = 0; i < pos.count; i++) {
    const bone = mesh.skeleton.bones[bones.getX(i)]!.name;
    if (!bone.startsWith("uniform/") && bone !== "head") continue;
    mesh.applyBoneTransform(i, v.fromBufferAttribute(pos, i)).multiplyScalar(actor.scale.x);
    if (Math.abs(v.x) < 0.115 && Math.abs(v.z) < 0.15 && v.y > 0.28)
      cushion = Math.min(cushion, v.y);
    if (v.x > 0.319 && v.x < 0.465 && bone.includes("thigh"))
      underDrawer = Math.max(underDrawer, v.y);
    low = Math.min(low, v.y);
    high = Math.max(high, v.y);
  }
  return { low, high, cushion, underDrawer };
}

test("a real skinned passenger sits on the cushions with boots on deck and hands by the controls", () => {
  for (const portrait of [1, 43]) {
    const team = crew();
    const advance = (t: number) =>
      team.advance(t, false, "idle", undefined, solo, { operator: { portrait } });
    advance(0);
    const actor = team.actors.get("operator")!;
    const helm = seatedBounds(actor);
    expect(actor.position.x).toBeCloseTo(7.8245, 4);
    expect(actor.position.z).toBeCloseTo(2.37, 4);
    expect(actor.position.y).toBe(0);
    expect(Math.abs(helm.cushion - 0.456)).toBeLessThan(0.015);
    expect(Math.abs(helm.low)).toBeLessThan(0.006);
    expect(helm.high).toBeLessThan(2.4);
    for (const side of [-1, 1]) {
      const hand = actor.getObjectByName("hand" + side)!;
      const palm = new T.Vector3(0.09, -0.016, 0).applyMatrix4(hand.matrixWorld);
      expect(
        palm.distanceTo(new T.Vector3(8.141, side < 0 ? 0.81 : 0.853, 2.37 + side * 0.351)),
      ).toBeLessThan(0.06);
    }
    expect(team.command("operator", { type: "sit", seat: "tea" })).toBe(true);
    advance(30);
    expect(team.actors.get("operator")).toBe(actor);
    expect(actor.position.x).toBeCloseTo(2.3885, 4);
    expect(Math.abs(actor.position.z - 1.483)).toBeLessThan(0.15);
    expect(Math.sin(actor.rotation.y)).toBeCloseTo(1);
    const stool = seatedBounds(actor);
    expect(stool.cushion).toBeGreaterThan(0.421);
    expect(stool.cushion).toBeLessThan(0.476);
    expect(Math.abs(stool.low)).toBeLessThan(0.006);
    expect(stool.underDrawer).toBeLessThan(0.6);
    expect(actor.getObjectByName("cup")!.scale.x).toBeLessThan(0.001);
    expect(actor.getObjectByName("prop-bowl")!.scale.x).toBeLessThan(0.001);
  }
});

test("F31 slots are on the writing board, counter and sink without changing server coordinates", () => {
  const snapshot = life([
    person("operator", "drink", table.id, "break"),
    person("peer", "wash", sink.id),
  ]);
  snapshot.surfaces.push(
    { ...sink, id: "01-counter", kind: "counter", slots: table.slots },
    { ...sink, id: "01-stove", kind: "stove" },
    { ...sink, id: "01-locker", kind: "locker" },
  );
  snapshot.items = snapshot.surfaces.flatMap((surface) =>
    surface.slots.map((_, slot) => ({
      id: surface.id + "-" + slot,
      kind: surface.kind === "stove" ? ("kettle" as const) : ("mug" as const),
      home: surface.id,
      state: "clean" as const,
      at: { surface: surface.id, slot },
    })),
  );
  const watch = new Watch(ids, layout);
  const roster = new Set(["operator", "peer"]);
  watch.advance(0, "idle", undefined, roster, snapshot);
  watch.advance(60, "idle", undefined, roster, snapshot);
  expect(watch.seats().find((s) => s.id === "tea")?.occupiedBy).toBe("operator");
  expect(watch.command("peer", { type: "sit", seat: "tea" })).toBe(false);
  expect(watch.command("peer", { type: "sit", seat: "break" })).toBe(false);
  const washing = watch.poses().find((p) => p.id === "peer")!;
  expect(washing.x).toBeCloseTo(6.2, 1);
  expect(washing.chore?.top).toBe(0.727);
  expect(table.slots[0]).toEqual([4.37, -2.414, 0.9465]);
  const items = watch.itemPlaces();
  expect(items).toHaveLength(10);
  const slots = new Set<string>();
  for (const placed of items) {
    if (!("at" in placed)) throw Error("expected a supported item");
    const { x, y, z } = placed.at;
    slots.add([x, y, z].join("/"));
    if (placed.item.home === table.id) {
      expect(x).toBeGreaterThan(1.98);
      expect(x).toBeLessThan(2.71);
      expect(z).toBeGreaterThan(0.76);
      expect(z).toBeLessThan(1.2);
      expect(y).toBe(0.74);
    } else {
      expect(x).toBeGreaterThan(5.67);
      expect(x).toBeLessThan(7.57);
      expect(z).toBeGreaterThan(0.45);
      expect(z).toBeLessThan(0.92);
      expect(y).toBe(placed.item.home === sink.id ? 0.727 : 0.899);
    }
  }
  expect(slots.size).toBe(items.length);
});

test("only one sleeper takes the deployed berth, leaving the aisle and the helm accessible", () => {
  const snapshot = life([person("operator", "sleep", "01-mat"), person("peer", "sleep", "01-mat")]);
  const watch = new Watch(ids, layout);
  const roster = new Set(["operator", "peer"]);
  for (const t of [0, 60]) watch.advance(t, "idle", undefined, roster, snapshot);
  expect(watch.poses().filter((p) => p.site === "starterBunk")).toHaveLength(1);
  expect(watch.poses().filter((p) => p.site.startsWith("spare01"))).toHaveLength(1);
  const team = crew();
  for (const t of [0, 60]) team.advance(t, false, "idle", undefined, solo, undefined, snapshot);
  const head = team.actors
    .get("operator")!
    .getObjectByName("head")!
    .getWorldPosition(new T.Vector3());
  expect(head.x).toBeGreaterThan(0.5);
  expect(head.x).toBeLessThan(1);
  expect(head.z).toBeCloseTo(0.823, 1);
  expect(head.y).toBeGreaterThan(0.66);
  expect(head.y).toBeLessThan(1);
});

test("only the server cup or bowl appears at the stool, including after a change of command", () => {
  const team = crew();
  for (const [i, kind] of (["mug", "plate", "bowl"] as const).entries()) {
    const user = person("operator", kind === "mug" ? "drink" : "eat", table.id, "tea");
    user.holding = kind;
    user.step!.item = kind;
    const snapshot = life([user]);
    snapshot.items = [{ id: kind, kind, home: table.id, state: "in-use", at: { person: user.id } }];
    for (const t of [i * 40, i * 40 + 30])
      team.advance(t, false, "idle", undefined, solo, undefined, snapshot);
    expect(team.items().drawn).toEqual([kind]);
    const actor = team.actors.get(user.id)!;
    const item = team.items().group(kind)!;
    expect(actor.getObjectByName("cup")!.scale.x).toBeLessThan(0.001);
    expect(actor.getObjectByName("prop-bowl")!.scale.x).toBeLessThan(0.001);
    if (kind !== "mug") {
      const base = item.children[0]!.getWorldPosition(new T.Vector3());
      expect(base.y).toBeCloseTo(0.74, 4);
      expect(item.position.z).toBeLessThan(1.2);
      expect(item.position.z).toBeGreaterThan(0.75);
    }
  }
  expect(team.command("operator", { type: "airlock" })).toBe(true);
  team.advance(155, false, "idle", undefined, solo);
  expect(team.items().drawn).toEqual([]);
  expect(team.actors.get("operator")!.position.y).toBe(0);
  expect(team.report()[0]?.readyToExit).toBe(true);
});

test("the legs pass between the throttle and console, with shins clear of the stool on both trips", () => {
  const team = crew();
  const tick = (time: number) => team.advance(time, false, "idle", undefined, solo);
  tick(0);
  const actor = team.actors.get("operator")!;
  const legs = [-1, 1].map((side) => ({
    hip: actor.getObjectByName("hip" + side)!,
    knee: actor.getObjectByName("knee" + side)!,
    ankle: actor.getObjectByName("ankle" + side)!,
  }));
  let crossings = 0;
  for (const [i, seat] of ["tea", "helm"].entries()) {
    expect(team.command("operator", { type: "sit", seat })).toBe(true);
    for (let frame = 1; frame <= 200; frame++) {
      tick(i * 10 + frame / 20);
      actor.updateMatrixWorld(true);
      for (const leg of legs) {
        const hip = new T.Vector3().setFromMatrixPosition(leg.hip.matrixWorld);
        const knee = new T.Vector3().setFromMatrixPosition(leg.knee.matrixWorld);
        const ankle = new T.Vector3().setFromMatrixPosition(leg.ankle.matrixWorld);
        // Sample the leg axis at the heights of the pressure-bearing parts.
        if (hip.y > 0.604 && knee.y < 0.604) {
          const p = knee.clone().lerp(hip, (0.604 - knee.y) / (hip.y - knee.y));
          if (p.x > 7.6 && p.z > 1.95 && p.z < 2.09) {
            crossings++;
            expect(p.x).toBeGreaterThan(8.259);
            expect(p.x).toBeLessThan(8.434);
          }
        }
        if (knee.y > 0.435) {
          const p = ankle.clone().lerp(knee, (0.435 - ankle.y) / (knee.y - ankle.y));
          expect(Math.abs(p.x - 2.3885) > 0.182 || Math.abs(p.z - 1.483) > 0.176).toBe(true);
        }
      }
    }
  }
  expect(crossings).toBeGreaterThan(0);
  expect(team.seats().find((s) => s.occupiedBy === "operator")?.id).toBe("helm");
});

test("four F31 sleepers keep individual places, stow the mats on waking and clear both hatches", () => {
  const roster = new Set(["one", "two", "three", "four"]);
  const snapshot = life([...roster].map((id) => person(id, "sleep", "01-mat")));
  const team = crew();
  const tick = (t: number) =>
    team.advance(t, false, "idle", undefined, roster, undefined, snapshot);
  tick(0);
  tick(60);
  const scene = team.actors.get("one")!.parent!;
  const rolls = () => scene.children.filter((o) => o.visible && o.name.startsWith("mat/"));
  const pads = rolls();
  expect(pads).toHaveLength(3);
  const span = new T.Box3();
  for (const pad of pads) {
    span.setFromObject(pad);
    expect(span.min.y).toBeCloseTo(0, 4);
    expect(span.min.x).toBeGreaterThan(4.2045 - 5.4);
    expect(span.max.x < 4.2045 - 1.15 || span.min.x > 4.2045 + 1.15).toBe(true);
    expect(span.min.z).toBeGreaterThan(2.67);
    for (const q of pads)
      if (q !== pad) expect(new T.Box3().setFromObject(q).intersectsBox(span)).toBe(false);
    const bodies = [...team.actors.values()].filter((a) => {
      const hip = a.getObjectByName("pelvis")!.getWorldPosition(new T.Vector3());
      return (
        Math.abs(hip.x - pad.position.x) < 0.13 &&
        Math.abs(hip.z - pad.position.z) < 0.07 &&
        hip.y < 0.26
      );
    });
    expect(bodies).toHaveLength(1);
  }
  expect(team.command("two", { type: "airlock" })).toBe(true);
  tick(100);
  expect(rolls()).toHaveLength(2);
  expect(team.report().find((p) => p.id === "two")?.readyToExit).toBe(true);
  const working = new Set(roster);
  for (const t of [101, 180]) team.advance(t, false, "work", working, roster, undefined, snapshot);
  expect(rolls()).toHaveLength(0);
});

test("the night watch reaches the stern past three sleeping people without stepping on the rolls", () => {
  const guests = ["one", "two", "three", "four"];
  const roster = new Set(["pilot", ...guests]);
  const snapshot = life(guests.map((id) => person(id, "sleep", "01-mat")));
  const watch = new Watch(ids, layout);
  const tick = (t: number) => watch.advance(t, "work", new Set(["pilot"]), roster, snapshot);
  tick(0);
  tick(25);
  expect(watch.poses().filter((p) => p.site.startsWith("spare01"))).toHaveLength(3);
  expect(watch.command("pilot", { type: "move", x: -0.75, z: 2.28 })).toBe(true);
  let clearance = Infinity;
  for (let frame = 1; frame <= 400; frame++) {
    tick(25 + frame / 20);
    const pilot = watch.poses().find((p) => p.id === "pilot")!;
    for (const [x, z] of [
      [-0.0455, 3.033],
      [2.0045, 3.124],
      [6.3495, 3.033],
    ] as const) {
      if (Math.abs(x - pilot.x) < 0.955)
        clearance = Math.min(clearance, Math.abs(z - pilot.z) - 0.323);
    }
  }
  expect(clearance).toBeGreaterThan(0.2);
  const stop = watch.poses().find((p) => p.id === "pilot")!;
  expect(stop.x).toBeLessThan(-0.48);
  expect(stop.settled).toBe(1);
});

test("when the shift ends, sleepers wait for a free patch before deploying, including on the next night", () => {
  const guests = ["one", "two", "three", "four"];
  const roster = new Set(guests);
  const snapshot = life(guests.map((id) => person(id, "sleep", "01-mat")));
  const watch = new Watch(ids, layout);
  const tick = (t: number, working: boolean) =>
    watch.advance(
      t,
      working ? "work" : "idle",
      working ? roster : undefined,
      roster,
      working ? undefined : snapshot,
    );
  tick(0, true);
  for (let day = 0; day < 2; day++) {
    tick(day * 400 + 1, false);
    tick(day * 400 + 145, false);
    const sites = watch.poses().map((p) => p.site);
    expect(
      sites.filter((s) => s.startsWith("spare01")),
      sites.join("/"),
    ).toHaveLength(3);
    expect(new Set(sites).size).toBe(4);
    expect(sites).toContain("starterBunk");
    tick(day * 400 + 160, true);
    tick(day * 400 + 300, true);
    expect(
      watch.poses().every((p) => !p.site.startsWith("spare01") && p.site !== "starterBunk"),
    ).toBe(true);
  }
});

test("seven invited agents gather by one stool, survive reconfiguration and resume when dismissed", () => {
  const team = crew();
  const roster = new Set(Array.from({ length: 7 }, (_, i) => "agent-" + i));
  const idsInOrder = [...roster];
  const tick = (t: number) => team.advance(t, false, "work", roster, roster);
  tick(0);
  expect(team.command("agent-0", { type: "move", x: 4.15, z: 2.37 })).toBe(true);
  tick(15);
  expect(team.gather(idsInOrder).joined).toEqual(idsInOrder);
  let gap = Infinity;
  for (let frame = 1; frame <= 320; frame++) {
    tick(15 + frame / 10);
    const hips = [...team.actors.values()].map((a) =>
      a.getObjectByName("pelvis")!.getWorldPosition(new T.Vector3()),
    );
    for (let i = 1; i < hips.length; i++)
      for (let j = 0; j < i; j++) gap = Math.min(gap, hips[i]!.distanceTo(hips[j]!));
  }
  expect(gap).toBeGreaterThan(0.42);
  const spot = () => team.seats().find((s) => s.id === "tea")?.occupiedBy;
  const seated = spot();
  expect(roster.has(seated!)).toBe(true);
  for (const actor of team.actors.values()) {
    expect(Math.hypot(actor.position.x - 2.3465, actor.position.z - 0.978)).toBeLessThan(2.81);
  }
  expect(team.report().filter((p) => p.action === "In a meeting")).toHaveLength(7);
  expect(team.gather([...idsInOrder].reverse()).waiting).toEqual([]);
  expect(spot()).toBe(seated);
  team.configure(ids, layout);
  tick(50);
  tick(110);
  expect(team.report().filter((p) => p.action === "In a meeting")).toHaveLength(7);
  expect(new Set(team.actors.keys())).toEqual(roster);
  team.gather([]);
  tick(180);
  expect(team.report().filter((p) => p.working)).toHaveLength(6);
  expect(team.report().find((p) => p.id === "agent-0")?.action).toBe("Waiting for orders");
  expect(team.report().some((p) => p.action === "In a meeting")).toBe(false);
});

test("a manual walk stops facing the last step, including across a late frame", () => {
  const watch = new Watch(ids, layout);
  const move = (x: number) => watch.command("operator", { type: "move", x, z: 2.37 });
  const pose = (time: number) => {
    watch.advance(time, "idle", undefined, solo);
    return watch.poses()[0]!;
  };
  pose(0);
  expect(move(1.25)).toBe(true);
  let lastStep = 0;
  for (let i = 1; i <= 600; i++) {
    const s = pose(i / 60);
    if (s.walk > 0) lastStep = s.yaw;
    if (s.site.startsWith("spot")) expect(Math.cos(s.yaw - lastStep)).toBeCloseTo(1, 5);
  }
  expect(Math.cos(lastStep)).toBeLessThan(-0.9);
  expect(move(3.5)).toBe(true);
  const atRest = pose(30);
  expect(atRest.site).toMatch(/^spot/);
  expect(Math.cos(atRest.yaw)).toBeCloseTo(1, 3);
  expect(move(NaN)).toBe(false);
  expect(Math.cos(pose(40).yaw)).toBeCloseTo(1, 3);
});

test("on the way to sleep and back, the pelvis lands on the rack before the boots leave the deck", () => {
  const team = crew();
  const snapshot = life([person("operator", "sleep", "01-mat")]);
  const tick = (t: number) => team.advance(t, false, "idle", undefined, solo, undefined, snapshot);
  team.advance(0, false, "work", solo, solo);
  tick(0);
  const actor = team.actors.get("operator")!;
  const pos = (bone: string) => actor.getObjectByName(bone)!.getWorldPosition(new T.Vector3());
  for (const waking of [false, true]) {
    if (waking) expect(team.command("operator", { type: "move", x: 4.2, z: 2.37 })).toBe(true);
    let seated = 0;
    for (let i = 1; i <= 520; i++) {
      const time = i / 30 + (waking ? 18 : 0);
      tick(time);
      const hip = pos("pelvis");
      if (hip.x < 0.2 && hip.z < 2.05) {
        const boots = [-1, 1].map((s) => pos("ankle" + s));
        expect(boots[0]!.distanceTo(boots[1]!)).toBeGreaterThan(0.14);
        for (const boot of boots) {
          if (boot.z < 1.25) expect(boot.y).toBeGreaterThan(0.733);
        }
      }
      if (hip.x > 0.28 || hip.z > 1.67 || hip.y > 0.8) continue;
      const head = pos("head");
      if (head.y > 1.29 && hip.z < 1.21 && Math.sin(actor.rotation.y) < -0.95) {
        const boots = [-1, 1].map((s) => pos("ankle" + s));
        const wrist = actor.getObjectByName("hand1")!;
        const palm = wrist.localToWorld(new T.Vector3(0.09, -0.016, 0));
        const supported = palm.y > 0.646 && palm.y < 0.706 && palm.z < 1.21;
        if (supported && boots.every((b) => b.y < 0.12 && b.z > 1.3)) seated++;
      }
      if (head.y < 1.2) expect(hip.z).toBeLessThan(1.22);
    }
    expect(seated).toBeGreaterThan(1);
    if (waking) expect(pos("pelvis").x).toBeGreaterThan(3.8);
    else expect(pos("head").z).toBeCloseTo(0.823, 1);
  }
});

test("each step towards the pilot chair and stool has a supporting boot, including on departure", () => {
  const team = crew();
  const tick = (time: number) => team.advance(time, false, "idle", undefined, solo);
  tick(0);
  const actor = team.actors.get("operator")!;
  const legs = [-1, 1].map((side) => actor.getObjectByName("ankle" + side)!);
  const sample = () => legs.map((leg) => leg.getWorldPosition(new T.Vector3()));
  let last = sample();
  for (const [i, seat] of ["tea", "helm"].entries()) {
    expect(team.command("operator", { type: "sit", seat })).toBe(true);
    let count = 0, gap = Infinity, slide = 0, speed = 0;
    for (let frame = 1; frame <= 720; frame++) {
      tick(i * 12 + frame / 60);
      const feet = sample();
      const action = team.report()[0]!.action;
      if (action === "Sitting down" || action === "Getting up") {
        const d = feet.map((foot, j) => foot.distanceTo(last[j]!));
        count++;
        gap = Math.min(gap, feet[0]!.distanceTo(feet[1]!));
        slide = Math.max(slide, Math.min(...d));
        speed = Math.max(speed, Math.max(...d) * 60);
      }
      last = feet;
    }
    expect(count).toBeGreaterThan(100);
    expect(gap).toBeGreaterThan(0.15);
    expect(slide).toBeLessThan(0.005);
    expect(speed).toBeLessThan(3.6);
  }
});
