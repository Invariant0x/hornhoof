import { LocaleProvider, type Language } from "#locale";
import { renderToStaticMarkup } from "react-dom/server";
import * as T from "three";
import { expect, test, vi } from "vitest";
import type { LifeSnapshotWithProfiles, WardrobeStyle } from "../../routines/contract/life";
import { appearance } from "../ui/web/appearance";
import { people } from "../ui/web/crew";
import View from "../ui/web/view";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
  texture: () => new T.Texture(),
}));

const plan = { rooms: [{ id: 1, x: 4.2045, y: -2.37, w: 11.891, d: 4.54 }], links: [] };
const tools = { lamp: () => new T.PointLight(), glow: () => new T.Sprite() };

function lifeSnapshot(
  id: string,
  level: number,
  wardrobeStyle: WardrobeStyle,
  activity: "rest" | "chat" = "rest",
): LifeSnapshotWithProfiles {
  const tier = level <= 2 ? 1 : level <= 5 ? 2 : level <= 8 ? 3 : 4;
  return {
    revision: level,
    seconds: 100,
    paused: false,
    initiative: true,
    people: [
      {
        id,
        name: "Alex",
        traits: { patience: 3, tidiness: 4, sociability: 3, chronotype: "even", drink: "tea", habits: [] },
        needs: { energy: 80, nourishment: 80, social: 80, comfort: 80 },
        room: 1,
        activity,
        motive: "motive.rest",
        biography: {
          origin: "orbital-dock",
          motivation: "map-quiet-routes",
          temperament: "steady",
          wardrobeStyle,
          joinedAt: 0,
          memory: [],
        },
        progress: {
          level,
          tier,
          xp: level * 100,
          acceptedTasks: level,
          levelFloorXp: 0,
          xpInLevel: 0,
          history: [],
        },
      },
    ],
    items: [],
    surfaces: [],
    goods: { tea: 10, cocoa: 5, rations: 10, reserve: 40, order: 90 },
    events: [],
    initiatives: [],
  };
}

function suitStats(group: T.Group) {
  let vertices = 0;
  const tiers = new Set<number>();
  group.traverse((obj) => {
    if (!(obj instanceof T.SkinnedMesh)) return;
    const pos = obj.geometry.getAttribute("position") as T.BufferAttribute;
    const uv = obj.geometry.getAttribute("uv") as T.BufferAttribute;
    const surface = obj.geometry.getAttribute("surface") as T.BufferAttribute;
    vertices = pos.count;
    for (let i = 0; i < surface.count; i++) {
      if (Math.round(surface.getX(i)) === 6) tiers.add(Math.floor((uv.getY(i) + 0.01) / 16) + 1);
    }
  });
  return { vertices, tiers: [...tiers].sort() };
}

test("appearance keeps identity across all 10 levels and varies uniform by wardrobeStyle", () => {
  const base = appearance("a1", { portrait: 42, gender: "male", skin: 0x865240, hair: 0x221811, level: 1 });
  for (let level = 1; level <= 10; level++) {
    const next = appearance("a1", {
      portrait: 42,
      gender: "male",
      skin: 0x865240,
      hair: 0x221811,
      level,
      wardrobeStyle: "tailored",
    });
    expect(next.portrait).toBe(base.portrait);
    expect(next.skin).toBe(base.skin);
    expect(next.hair).toBe(base.hair);
    expect(next.height).toBe(base.height);
    expect(next.headWidth).toBe(base.headWidth);
    expect(next.tier).toBe(level <= 2 ? 1 : level <= 5 ? 2 : level <= 8 ? 3 : 4);
  }

  const tailored = appearance("a1", { portrait: 42, level: 5, wardrobeStyle: "tailored" });
  const field = appearance("a1", { portrait: 42, level: 5, wardrobeStyle: "field" });
  const minimal = appearance("a1", { portrait: 42, level: 5, wardrobeStyle: "minimal" });
  const accent = appearance("a1", { portrait: 42, level: 5, wardrobeStyle: "accent" });
  expect(new Set([tailored.set, field.set, minimal.set, accent.set]).size).toBe(4);
  expect(new Set([tailored.cloth, field.cloth, minimal.cloth, accent.cloth]).size).toBe(4);
  expect(tailored.pouchMode).toBe("none");
  expect(field.pouchMode).toBe("dual");
  expect(minimal.pouchMode).toBe("single");
  expect(field.cuffRolled).toBe(true);
  expect(tailored.cuffRolled).toBe(false);
});

test("crew builds distinct geometry and UV tiers for Lv 1, 4, 7, 10 and defers rebuild while talking", () => {
  const roster = new Set(["op"]);
  const cast = { op: { name: "Alex", portrait: 14, gender: "male" as const, skin: 0x865240 } };
  const team = people(new T.Group(), tools);
  team.configure(new Set([1]), plan);

  const counts: number[] = [];
  for (const [t, level, expectedTier] of [
    [1, 1, 1],
    [2, 4, 2],
    [3, 7, 3],
    [4, 10, 4],
  ] as const) {
    team.advance(t, false, "idle", undefined, roster, cast, lifeSnapshot("op", level, "field"));
    const stats = suitStats(team.actors.get("op")!);
    expect(stats.tiers).toEqual([expectedTier]);
    counts.push(stats.vertices);
  }
  expect(new Set(counts).size).toBe(4);

  const beforeTalk = team.actors.get("op")!;
  const beforePos = beforeTalk.position.clone();
  const beforeSeat = team.seats().find((s) => s.occupiedBy === "op")?.id;

  // During talk or chat activity, mesh must not be rebuilt.
  team.advance(5, true, "idle", undefined, roster, cast, lifeSnapshot("op", 1, "tailored", "chat"));
  expect(team.actors.get("op")).toBe(beforeTalk);

  team.advance(6, false, "idle", undefined, roster, cast, lifeSnapshot("op", 1, "tailored", "chat"));
  expect(team.actors.get("op")).toBe(beforeTalk);

  // Once conversation finishes, rebuild applies new uniform while preserving position and seat.
  team.advance(7, false, "idle", undefined, roster, cast, lifeSnapshot("op", 1, "tailored", "rest"));
  const afterTalk = team.actors.get("op")!;
  expect(afterTalk).not.toBe(beforeTalk);
  expect(suitStats(afterTalk).tiers).toEqual([1]);
  expect(afterTalk.position.x).toBeCloseTo(beforePos.x);
  expect(afterTalk.position.z).toBeCloseTo(beforePos.z);
  expect(team.seats().find((s) => s.occupiedBy === "op")?.id).toBe(beforeSeat);
});

test("roster view renders localized level badges without extra buttons", () => {
  const cases: readonly [Language, string][] = [
    ["en", "Lv 7"],
    ["ru", "Ур. 7"],
    ["pt-BR", "Nv 7"],
  ];
  for (const [language, want] of cases) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View
          roster={[
            { id: "op", name: "Alex", room: "Pilot cabin", action: "Resting", working: false, level: 7 },
            { id: "m2", name: "Bo", room: "Pilot cabin", action: "Resting", working: false },
          ]}
        />
      </LocaleProvider>,
    );
    expect(html).toContain(want);
    expect(html.match(/<button /g)).toHaveLength(2);
  }
});
