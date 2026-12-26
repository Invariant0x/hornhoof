import type { Directory, Member } from "@contract";
import type { Language } from "#locale";
import { profileOf } from "./profiles";
import { listSkills } from "./skills";

/** What a person changed on an open card: the new values, and what each field held when they first changed it. The card
 * shows the current agent with these on top, so another window's change is neither lost nor silently overwritten. A
 * cleared field stays an edit: its key is present with `undefined`. */
export type Edits = { fields: Partial<Member>; base: Partial<Member>; provider?: string };
export const noEdits: Edits = { fields: {}, base: {} };

type Values = Record<string, unknown>;
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const keysOf = (...values: object[]) => [...new Set(values.flatMap((v) => Object.keys(v)))] as (keyof Member)[];

export function draftOf(current: Member, edits: Edits): Member {
  return { ...current, ...edits.fields };
}

const ofProvider = ["model", "effort"] as const;

/** A model and effort mean something only to the provider they were chosen for: under another one those two edits are
 * dropped and every other stays. */
export function onProvider(edits: Edits, provider?: string): Edits {
  if (!ofProvider.some((key) => key in edits.fields) || edits.provider === provider) return edits;
  const fields = { ...edits.fields };
  const base = { ...edits.base };
  for (const key of ofProvider) {
    delete fields[key];
    delete base[key];
  }
  return { fields, base };
}

/** Records what `next` changes against the draft shown. A field typed back to the value it had when first changed is no
 * edit. That remembered value decides, not the current agent: while a write is on its way the agent already holds what
 * was sent, and a refused write must still find it here. */
export function edit(current: Member, edits: Edits, next: Member, provider?: string): Edits {
  const shown = draftOf(current, edits);
  const fields: Values = { ...edits.fields };
  const base: Values = { ...edits.base };
  for (const key of keysOf(shown, next)) {
    if (same(shown[key], next[key])) continue;
    if (!(key in fields)) base[key] = current[key];
    if (same(base[key], next[key])) {
      delete fields[key];
      delete base[key];
    } else fields[key] = next[key];
  }
  const chosen = ofProvider.some((key) => key in fields);
  return { fields, base, ...(chosen && provider ? { provider } : {}) } as Edits;
}

/** The edited fields another window has changed since: now neither what the person started from nor what they typed. */
export function changedElsewhere(current: Member, edits: Edits): (keyof Member)[] {
  return keysOf(edits.fields).filter(
    (key) => !same(current[key], edits.base[key]) && !same(current[key], edits.fields[key]),
  );
}

/** Drops the edits a confirmed write has kept (`sent`, written as `saved`); one changed again meanwhile stays, now
 * measured from what was written. */
export function forget(edits: Edits, sent: Edits, saved: Member): Edits {
  const fields: Values = { ...edits.fields };
  const base: Values = { ...edits.base };
  for (const key of keysOf(sent.fields)) {
    if (!(key in fields)) continue;
    if (same(fields[key], sent.fields[key])) {
      delete fields[key];
      delete base[key];
    } else base[key] = saved[key];
  }
  return { ...edits, fields, base } as Edits;
}

type FieldWords = {
  changedElsewhere: string;
  name: string;
  role: string;
  manager: string;
  photo: string;
  instruction: string;
  model: string;
  effort: string;
  profiles: string;
  skills: string;
  otherField: string;
};

const fieldName: Partial<Record<keyof Member, keyof FieldWords>> = {
  name: "name",
  role: "role",
  managerId: "manager",
  photo: "photo",
  prompt: "instruction",
  model: "model",
  effort: "effort",
  profiles: "profiles",
  skills: "skills",
  customSkills: "skills",
};

function valueNow(member: Member, key: keyof Member, data: Directory, language: Language): string {
  if (key === "photo") return "";
  if (key === "managerId") return data.members.find((m) => m.id === member.managerId)?.name ?? "—";
  if (key === "profiles") return member.profiles?.map((id) => profileOf(id)?.[language][0] ?? id).join(", ") || "—";
  if (key === "skills") {
    const labels = new Map(listSkills(member, language).map((s) => [s.id, s.label]));
    return member.skills?.map((id) => labels.get(id) ?? id).join(", ") || "—";
  }
  if (key === "customSkills") return member.customSkills?.map((s) => s.label).join(", ") || "—";
  const value = member[key];
  if (typeof value !== "string" || !value) return "—";
  return value.length > 60 ? value.slice(0, 60) + "…" : value;
}

/** One line naming what another window changed under the person's edits, with the value each field holds now. */
export function elsewhereLine(
  current: Member,
  keys: readonly (keyof Member)[],
  data: Directory,
  language: Language,
  words: FieldWords,
): string {
  const parts = keys.map((key) => {
    const value = valueNow(current, key, data, language);
    const name = words[fieldName[key] ?? "otherField"];
    return value ? `${name}: ${value}` : name;
  });
  return `${words.changedElsewhere} ${[...new Set(parts)].join("; ")}`;
}
