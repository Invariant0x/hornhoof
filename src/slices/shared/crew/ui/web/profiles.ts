import type { Language } from "#locale";
import catalog from "../../contract/profile-catalog.json";

/**
 * F06/F04, F54: a broad work profile. Per language: name, short description, the captain's instruction and acceptance
 * (together the one short instruction the profile puts into the agent's prompt). It is found only by its name and its
 * aliases: which profile a task needs is the first officer's choice, never guessed from the words of a request.
 */
export type Profile = (typeof catalog)[number];

const fold = (s: string) => s.normalize("NFKC").trim().toLowerCase().replaceAll("ё", "е");
/** The words a profile answers to in one language: its name first, then its aliases. */
function words(profile: Profile, language: Language): string[] {
  return [profile[language][0] ?? profile.id, ...profile.aliases[language]].map(fold);
}

export const profileOf = (id: string | undefined): Profile | undefined => catalog.find((p) => p.id === id);

/**
 * Profiles a typed query finds, best first: the name, then an exact alias, then a name or alias that contains the query.
 * The first officer's own profile is found only for the officer, so a search never hands its rights to anyone else.
 */
export function findProfiles(query: string, language: Language, { officer = false } = {}): Profile[] {
  const q = fold(query);
  if (!q) return [];
  const rank = (p: Profile) => {
    const list = words(p, language);
    if (list[0] === q) return 3;
    if (list.includes(q)) return 2;
    return list.some((w) => w.includes(q)) ? 1 : 0;
  };
  return catalog
    .filter((p) => officer || !p.officerOnly)
    .map((p) => ({ p, score: rank(p) }))
    .filter((x) => x.score > 0)
    .sort((a, b) => b.score - a.score)
    .map((x) => x.p);
}

/**
 * The one short instruction each chosen profile puts into the agent's prompt: its name, the captain's instruction and
 * acceptance, once per profile however often it is listed. An unknown id adds nothing (the server refuses it).
 */
export function profileInstructions(ids: readonly string[] | undefined, language: Language): string[] {
  return [...new Set(ids ?? [])].flatMap((id) => {
    const text = profileOf(id)?.[language];
    return text ? [[text[0], text[2], text[3]].map((part) => part?.trim()).filter(Boolean).join("\n")] : [];
  });
}

/** F06 P4: the areas of work the officer's plan may name for a task: id and name, never the officer's coordination. */
export const profileOptions = (language: Language): { id: string; label: string }[] =>
  catalog.filter((p) => !p.officerOnly).map((p) => ({ id: p.id, label: p[language][0] ?? p.id }));
