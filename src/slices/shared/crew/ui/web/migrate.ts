import type { Directory, Member } from "@contract";
import catalog from "../../contract/profile-catalog.json";
import { OFFICER_ID } from "./aboard";
import { isPrivilegedSkillId, resolveCatalogSkillId } from "./skills";

/**
 * F06: a crew saved before profiles gets them when it is read, never saved by itself (the owner's next save sends it).
 * - Only an unambiguous match: every skill of the agent, past the privileged ones, is a catalog skill of one profile.
 *   Mixed areas, unknown names, own skills, a hand-written prompt or no skills: no profile, the owner chooses.
 * - Nothing is written to people, the first officer (its coordination is fixed) or an excluded member.
 * - Every migrated agent is marked `skillsetVersion: 3` with `skillsetFrom` (the version before, 0 = none), so a
 *   repeat changes nothing and `revertProfiles` gives the stored document back byte for byte.
 */
const VERSION = 3;
const profileOfSkill = new Map(catalog.filter((p) => !p.officerOnly).flatMap((p) => p.skills.map((id) => [id, p.id] as const)));

function matchOf(member: Member): string | undefined {
  if (member.prompt?.trim() || member.customSkills?.length) return undefined;
  const found = new Set<string | undefined>();
  for (const name of member.skills ?? []) {
    if (isPrivilegedSkillId(name)) continue;
    const id = resolveCatalogSkillId(name);
    found.add(id && profileOfSkill.get(id));
  }
  const [only, ...more] = found;
  return more.length ? undefined : only;
}

const migrates = (m: Member) =>
  m.kind === "agent" && m.id !== OFFICER_ID && !m.excluded && (m.skillsetVersion ?? 0) < VERSION && m.profiles === undefined;

export function migrateProfiles(data: Directory): Directory {
  if (!data.members.some(migrates)) return data;
  const members = data.members.map((m) => {
    if (!migrates(m)) return m;
    const profile = matchOf(m);
    return { ...m, ...(profile ? { profiles: [profile] } : {}), skillsetVersion: VERSION, skillsetFrom: m.skillsetVersion ?? 0 };
  });
  return { ...data, members };
}

export function revertProfiles(data: Directory): Directory {
  const members = data.members.map((m) => {
    if (m.skillsetFrom === undefined) return m;
    const { profiles: _added, skillsetFrom: _from, ...rest } = m;
    // The old version goes back to its own place; an agent that had none loses the mark.
    if (m.skillsetFrom) return { ...rest, skillsetVersion: m.skillsetFrom };
    const { skillsetVersion: _marked, ...before } = rest;
    return before;
  });
  return { ...data, members };
}
