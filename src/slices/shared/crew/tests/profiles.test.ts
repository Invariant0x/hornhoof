import { expect, test } from "vitest";
import profiles from "../contract/profile-catalog.json";
import skills from "../contract/skill-catalog.json";
import routing from "./profile-routing.json";
import { findProfiles, profileOf } from "../ui/web/profiles";
import { isPrivilegedSkillId } from "../ui/web/skills";

const languages = ["en", "ru", "pt-BR"] as const;
const fold = (s: string) => s.normalize("NFKC").trim().toLowerCase().replaceAll("ё", "е");
const officerOnly = profiles.filter((p) => p.officerOnly);

test("the catalog holds the owner's 18 broad profiles, each named and described in every language", () => {
  expect(profiles).toHaveLength(18);
  expect(new Set(profiles.map((p) => p.id)).size).toBe(18);
  for (const p of profiles) {
    expect(p.id).toMatch(/^[a-z0-9]+(?:-[a-z0-9]+)*$/);
    for (const language of languages) {
      const [name, about, instruction, acceptance] = p[language];
      // The captain's basis: the instruction and the acceptance go into the agent's prompt.
      expect(instruction?.trim().length, p.id + " " + language).toBeGreaterThan(0);
      expect((instruction?.length ?? 0), p.id + " " + language).toBeLessThanOrEqual(700);
      expect(acceptance?.trim().length, p.id + " " + language).toBeGreaterThan(0);
      expect((acceptance?.length ?? 0), p.id + " " + language).toBeLessThanOrEqual(300);
      // A chip carries the name: it stays short enough for the card in every language.
      expect(name?.trim().length, p.id + " " + language).toBeGreaterThan(0);
      expect((name?.length ?? 0), p.id + " " + language).toBeLessThanOrEqual(40);
      expect(about?.trim().length, p.id + " " + language).toBeGreaterThan(0);
      expect((about?.length ?? 0), p.id + " " + language).toBeLessThanOrEqual(160);
      expect(p.aliases[language].every((a) => a.trim() && a.length <= 40), p.id + " " + language).toBe(true);
    }
  }
});

test("a narrow skill is no post: each catalog skill sits in at most one profile, and every link is a real skill", () => {
  const known = new Set(skills.map((s) => s.id));
  const seen = new Map<string, string>();
  for (const p of profiles)
    for (const id of p.skills) {
      expect(known.has(id), p.id + " → " + id).toBe(true);
      expect(seen.get(id), id).toBeUndefined();
      seen.set(id, p.id);
    }
});

test("the officer's coordination is one profile holding the officer's eight skills; no other profile gives mission or ops rights", () => {
  expect(officerOnly.map((p) => p.id)).toEqual(["coordination"]);
  expect([...(officerOnly[0]?.skills ?? [])].sort()).toEqual(
    ["mission-dialogue", "mission-scope", "mission-research", "mission-team", "mission-display", "mission-steward", "ops-schedule", "ops-meeting"].sort(),
  );
  for (const p of profiles.filter((x) => !x.officerOnly)) {
    expect(p.skills.filter(isPrivilegedSkillId), p.id).toEqual([]);
    // Not through an alias either: a privileged skill's name never leads to another profile.
    for (const s of skills.filter((x) => isPrivilegedSkillId(x.id)))
      for (const language of languages) expect(findProfiles(s[language][0] ?? s.id, language).map((x) => x.id)).not.toContain(p.id);
  }
});

test("search words never lead to two profiles, and a profile's own name finds it first", () => {
  for (const language of languages) {
    const owner = new Map<string, string>();
    for (const p of profiles) {
      const words = [p[language][0] ?? p.id, ...p.aliases[language]];
      for (const word of words) {
        const key = fold(word);
        expect(owner.get(key) ?? p.id, language + ": " + word).toBe(p.id);
        owner.set(key, p.id);
      }
      expect(findProfiles(p[language][0] ?? p.id, language, { officer: !!p.officerOnly })[0]?.id).toBe(p.id);
    }
  }
});

test("a profile is found by its name and its aliases only; the officer's profile is not offered to anyone else", () => {
  const cases: [string, (typeof languages)[number], string][] = [
    ["iOS", "en", "software"],
    ["Программист", "ru", "software"],
    ["Desenvolvedor", "pt-BR", "software"],
    ["дизайн-система", "ru", "ux-ui"],
    ["Локализация", "ru", "content"],
  ];
  for (const [query, language, id] of cases) expect(findProfiles(query, language)[0]?.id, query).toBe(id);
  // A skill's name is no search word: which profile a task needs is the officer's choice, not a guess by words.
  expect(findProfiles("Отладка", "ru")).toEqual([]);
  expect(findProfiles("Cohort analysis", "en")).toEqual([]);
  expect(findProfiles("Координация команды", "ru", { officer: false }).map((p) => p.id)).not.toContain("coordination");
  expect(findProfiles("Координация команды", "ru", { officer: true })[0]?.id).toBe("coordination");
  expect(profileOf("software")?.ru[0]).toBe("Разработка ПО");
  expect(profileOf("no-such")).toBeUndefined();
});

test("the captain's request/negative pairs are data to check the officer's choice, one per profile, never code", () => {
  expect(routing.map((r) => r.id)).toEqual(profiles.map((p) => p.id));
  for (const row of routing)
    for (const language of languages) {
      expect(row[language].request.trim().length, row.id + " " + language).toBeGreaterThan(0);
      expect(row[language].negative.trim().length, row.id + " " + language).toBeGreaterThan(0);
    }
  // The catalog carries no routing words any more.
  for (const p of profiles) expect(Object.keys(p), p.id).not.toContain("cues");
});

test("3d-animation names the game model's checks in every language, only as needed; the catalog keeps its profiles", () => {
  expect(profiles.map((p) => p.id)).toEqual([
    "software", "release-ops", "security", "product", "ux-ui", "brand", "3d-animation", "video-audio", "research",
    "data-analytics", "marketing", "content", "sales", "support", "finance", "markets", "operations", "coordination",
  ]);
  const markers = {
    en: {
      game: /\bgame\b/, needed: /\b(?:if|where|as) needed\b/, source: /\bsources?\b/, retopology: /\bretopology\b/,
      uv: /\buvs?\b/, bake: /\bbak(?:e|ing)\b/, reimport: /\bre-?import/, silhouette: /\bsilhouette/,
      seams: /\b(?:seams?|joints?)\b/, frame: /\bframe\b/, device: /\bdevice\b/,
    },
    ru: {
      game: /игров/, needed: /при необходимости/, source: /исходник/, retopology: /ретопологи/, uv: /\buv\b/,
      bake: /запек/, reimport: /повторн\S* импорт/, silhouette: /силуэт/, seams: /стык/, frame: /кадр/, device: /устройств/,
    },
    "pt-BR": {
      game: /\bjogos?\b/, needed: /\b(?:se|quando) necessário\b/, source: /\bfontes?\b/, retopology: /\bretopologia\b/,
      uv: /\buvs?\b/, bake: /\bbak(?:e|ing)\b/, reimport: /\breimporta/, silhouette: /\bsilhueta/,
      seams: /\b(?:encaixes?|costuras?)\b/, frame: /\bquadro\b/, device: /\bdispositivo/,
    },
  } satisfies Record<(typeof languages)[number], Record<string, RegExp>>;
  const animation = profiles.find((p) => p.id === "3d-animation");
  for (const language of languages) {
    const [, , instruction = "", acceptance = ""] = animation?.[language] ?? [];
    const text = fold(instruction + " " + acceptance);
    for (const [name, marker] of Object.entries(markers[language])) expect(text, language + " " + name).toMatch(marker);
    // Not a demand to rework every asset: the game model only, as needed.
    expect(fold(instruction), language).not.toMatch(/\b(?:all|every) assets?\b|все ассеты|todos os assets/);
    // The captain's final text: short sentences, each check named once.
    expect(instruction, language).not.toContain(";");
    const once = (marker: RegExp) => fold(instruction).match(new RegExp(marker.source, "g"))?.length ?? 0;
    expect(once(markers[language].silhouette), language + " silhouette once").toBe(1);
    expect(once(markers[language].seams), language + " seams once").toBe(1);
  }
});
