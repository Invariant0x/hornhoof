import { LocaleProvider, type Language } from "#locale";
import { renderToStaticMarkup } from "react-dom/server";
import * as T from "three";
import { expect, test, vi } from "vitest";
import type { WorldPerson } from "../../routines/contract/world";
import { appearance } from "../ui/web/appearance";
import View from "../ui/web/view";
import { crew as team_, person, world } from "./world";

vi.mock("#graphics", async (original) => ({
  ...(await original<typeof import("#graphics")>()),
  texture: () => new T.Texture(),
}));

function leveled(level: number, wardrobeStyle: NonNullable<WorldPerson["biography"]>["wardrobeStyle"]) {
  const biography = {
    origin: "orbital-dock",
    motivation: "map-quiet-routes",
    temperament: "steady",
    wardrobeStyle,
    joinedAt: 0,
    memory: [],
  } as NonNullable<WorldPerson["biography"]>;
  const progress = {
    level,
    tier: level <= 2 ? 1 : level <= 5 ? 2 : level <= 8 ? 3 : 4,
    xp: level * 100,
    acceptedTasks: level,
    levelFloorXp: 0,
    xpInLevel: 0,
    history: [],
  } as unknown as NonNullable<WorldPerson["progress"]>;
  return world([person("op", 4, 2.37, { biography, progress })]);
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

test("crew builds distinct geometry and UV tiers for Lv 1, 4, 7, 10 and follows the wardrobe", () => {
  const roster = new Set(["op"]);
  const cast = { op: { name: "Alex", portrait: 14, gender: "male" as const, skin: 0x865240 } };
  const team = team_();
  const counts: number[] = [];
  for (const [t, level, expectedTier] of [
    [1, 1, 1],
    [2, 4, 2],
    [3, 7, 3],
    [4, 10, 4],
  ] as const) {
    team.advance(t, roster, cast, leveled(level, "field"));
    const stats = suitStats(team.actors.get("op")!);
    expect(stats.tiers).toEqual([expectedTier]);
    counts.push(stats.vertices);
  }
  expect(new Set(counts).size).toBe(4);
  const before = team.actors.get("op")!;
  team.advance(5, roster, cast, leveled(1, "tailored"));
  expect(team.actors.get("op")).not.toBe(before);
  expect(suitStats(team.actors.get("op")!).tiers).toEqual([1]);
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
