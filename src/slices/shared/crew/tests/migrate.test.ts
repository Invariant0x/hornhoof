import { expect, test, vi } from "vitest";
import type { Directory, Member } from "@contract";
import oldCrew from "./old-crew.json";
import migratedCrew from "./old-crew-migrated.json";

// F06: an old crew (saved before profiles) is migrated when it is read, reversibly. Liza 21.12:
// - on the client at read time, never saving by itself;
// - a profile only on an unambiguous match (every catalog skill of the agent in one profile); mixed, unknown,
//   empty or hand-edited agents get none; nothing is written to the first officer (or to an excluded member);
// - `skillsetFrom` keeps the previous version, so the undo gives the stored document back byte for byte.
const saved = vi.hoisted(() => ({ read: vi.fn(), save: vi.fn() }));
vi.mock("#storage", () => saved);

import { agentPrompt } from "../ui/web/skills";
import { savedTeam } from "../ui/web/savedTeam";
import { localizeTeam } from "../ui/web/staffing";
import { migrateProfiles, revertProfiles } from "../ui/web/migrate";

const copy = (value: unknown): Directory => JSON.parse(JSON.stringify(value));
const old = () => copy(oldCrew);
const byId = (data: Directory, id: string): Member | undefined => data.members.find((m) => m.id === id);
const migrationKeys = new Set(["profiles", "skillsetVersion", "skillsetFrom"]);
const handFields = (m: Member | undefined) => JSON.stringify(Object.entries(m ?? {}).filter(([key]) => !migrationKeys.has(key)));

test("an old crew gets exactly the expected profiles and version marks", () => {
  expect(migrateProfiles(old())).toEqual(copy(migratedCrew));
});

test("ids and every field the owner or the plan wrote stay byte for byte; the officer and the excluded are untouched", () => {
  const before = old();
  const after = migrateProfiles(old());
  expect(after.members.map((m) => m.id)).toEqual(before.members.map((m) => m.id));
  for (const m of before.members) expect(handFields(byId(after, m.id))).toBe(handFields(m));
  for (const id of ["captain", "mira", "botanist"]) expect(JSON.stringify(byId(after, id))).toBe(JSON.stringify(byId(before, id)));
  expect(after.subscriptions).toEqual(before.subscriptions);
  expect(after.machines).toEqual(before.machines);
});

test("only an unambiguous match gets a profile, also through old skill names", () => {
  const after = migrateProfiles(old());
  expect(byId(after, "dev-1")?.profiles).toEqual(["software"]);
  expect(byId(after, "engineer")?.profiles).toEqual(["software"]);
  // mixed areas, only the privileged duty skill, an unknown name with hand edits: the owner chooses
  for (const id of ["tech", "cook", "watch-1", "mixed-1", "own-1"]) expect(byId(after, id)).not.toHaveProperty("profiles");
});

test("a repeat changes nothing, and the input is not changed in place", () => {
  const input = old();
  const once = migrateProfiles(input);
  expect(input).toEqual(old());
  expect(migrateProfiles(once)).toEqual(once);
});

test("the undo gives the old document back byte for byte", () => {
  expect(JSON.stringify(revertProfiles(migrateProfiles(old())))).toBe(JSON.stringify(old()));
});

test("the prompt of an agent without a new profile is the same; a migrated profile adds its one short instruction", () => {
  const before = old();
  const after = migrateProfiles(old());
  for (const id of ["own-1", "tech", "mixed-1"]) {
    const [was, now] = [byId(before, id), byId(after, id)];
    expect(was && now && agentPrompt(now, "ru")).toBe(was && agentPrompt(was, "ru"));
  }
  const dev = byId(after, "dev-1");
  expect(dev && agentPrompt(dev, "ru")).toContain("Разработка ПО");
});

test("reading the crew migrates it for the screen but saves nothing by itself", () => {
  saved.read.mockReturnValue(old());
  const shown = localizeTeam(savedTeam(), "ru");
  expect(byId(shown, "dev-1")?.profiles).toEqual(["software"]);
  expect(saved.save).not.toHaveBeenCalled();
});
