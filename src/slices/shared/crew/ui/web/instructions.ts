import type { Language } from "#locale";
import type { Member } from "@contract";
import catalog from "../../contract/profile-catalog.json";
import { OFFICER_ID } from "./aboard";
import { findProfiles, type Profile } from "./profiles";
import { isPrivilegedSkillId, listSkills, matchesSkill, skillIds, type Skill } from "./skills";

/**
 * U2/F06: what the agent's work instructions offer and how a choice changes the agent. A profile is one id in
 * `profiles`: it adds its one short instruction to the prompt and copies no skills. The first officer's coordination is
 * the officer's alone: one fixed profile on the officer's card, its eight internal skills never listed, and nothing of
 * it offered, found or granted to anyone else.
 */
// `officerId` is the first officer by role (`officerOf`); one who held the place before is not.
export const isOfficer = (member: Member, officerId: string = OFFICER_ID) => member.id === officerId;
export const fixedProfile = (profile: Profile) => !!profile.officerOnly;

/** The profiles the agent holds: its own choice, once each, and for the officer its coordination. */
export function chosenProfiles(member: Member, officerId?: string): string[] {
  const own = [...new Set(member.profiles ?? [])].filter((id) => catalog.some((p) => p.id === id && !p.officerOnly));
  return isOfficer(member, officerId) ? ["coordination", ...own] : own;
}

/** The skills the card lists: the internal roles of the first officer are never among them, for anyone. */
export const listedSkills = (member: Member, language: Language): Skill[] =>
  listSkills(member, language).filter((skill) => !isPrivilegedSkillId(skill.id));

/**
 * The profiles and skills the base shows for a query. An empty query shows them all; a query finds a profile by its
 * name and aliases only, and a skill by its names and instruction.
 */
export function choiceOf(
  member: Member,
  language: Language,
  query: string,
  officerId?: string,
): { profiles: Profile[]; skills: Skill[] } {
  const officer = isOfficer(member, officerId);
  const profiles = query.trim() ? findProfiles(query, language, { officer }) : catalog.filter((p) => officer || !p.officerOnly);
  return { profiles, skills: listedSkills(member, language).filter((skill) => matchesSkill(skill, query)) };
}

/** Switches one skill on or off; a privileged skill stays as it is, and nobody gets one here. */
export function switchSkill(member: Member, id: string): string[] {
  const active = skillIds(member);
  if (isPrivilegedSkillId(id)) return active;
  return active.includes(id) ? active.filter((x) => x !== id) : [...active, id];
}

/**
 * Checks or unchecks a profile: its id alone, so unchecking restores exactly what was there before. The skills, the
 * prompt and the other profiles stay; the coordination never changes here.
 */
export function setProfile(member: Member, profile: Profile, on: boolean): Pick<Member, "profiles"> {
  const own = (member.profiles ?? []).filter((id) => id !== profile.id);
  if (fixedProfile(profile)) return { profiles: member.profiles };
  const next = on ? [...own, profile.id] : own;
  return { profiles: next.length ? next : undefined };
}

/** What the agent holds first, then the rest, each in its own order. */
export const heldFirst = <T>(list: readonly T[], held: (item: T) => boolean): T[] => [
  ...list.filter(held),
  ...list.filter((item) => !held(item)),
];
