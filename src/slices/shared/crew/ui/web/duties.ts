import type { Directory, Member } from "@contract";
import type { Language } from "#locale";
import duties from "../../contract/duties.json";
import { officerOf } from "./aboard";

// F95: the standing duties a project wants somebody to hold, one table (contract/duties.json): the first officer
// recommends from it and the captain hires from it.
/** The catalog profile (area of work) that makes a project one of software development. */
export const SOFTWARE_AREA = "software";

export type Duty = {
  /** Names the row for code; the order of the table means nothing. */
  key: string;
  skill: string;
  softwareOnly: boolean;
  department?: string;
  reportsToOfficer?: boolean;
  title: Record<Language, string>;
  note: Record<Language, string>;
};

export const DUTIES: readonly Duty[] = duties;
const skillOf = (key: string) => {
  const duty = DUTIES.find((row) => row.key === key);
  if (!duty) throw Error(`no duty ${key}`);
  return duty.skill;
};
export const WATCH_SKILL = skillOf("watch");
export const ARCHITECT_SKILL = skillOf("architecture");

const fold = (value: string) => value.normalize("NFKC").trim().toLowerCase();
const aboard = (team: Directory) => team.members.filter((member) => !member.excluded);

/** The duty among these skill ids, if any. */
export const dutyOf = (skills: readonly string[]) => DUTIES.find((duty) => skills.some((s) => fold(s) === duty.skill));

/** The crew with what the host knows of the project; the fact is never written to the crew record. */
export type ProjectTeam = Directory & { repositoryConnected?: boolean };

/** By structured facts, never by words: a repository is connected, or somebody aboard works in software development. */
export const softwareTeam = (team: ProjectTeam) =>
  !!team.repositoryConnected || aboard(team).some((member) => member.profiles?.includes(SOFTWARE_AREA));

export const holdsSkill = (member: Member, skill: string) =>
  [...(member.skills ?? []), ...(member.customSkills ?? []).map((c) => c.id)].some((s) => fold(s) === skill);

export const dutyHeld = (team: Directory, skill: string) =>
  aboard(team).some((member) => member.kind === "agent" && holdsSkill(member, skill));

/** The duties this project has a place for and nobody holds: what the captain can hire. */
export const vacantDuties = (team: ProjectTeam, software = softwareTeam(team)): Duty[] =>
  DUTIES.filter((duty) => (!duty.softwareOnly || software) && !dutyHeld(team, duty.skill));

/** The vacant duties the captain has not refused: what is recommended. */
export const openDuties = (team: ProjectTeam, software?: boolean): Duty[] =>
  vacantDuties(team, software).filter((duty) => !team.declinedDuties?.includes(duty.skill));

export const declineDuties = (team: Directory, skills: readonly string[]): Directory =>
  skills.length ? { ...team, declinedDuties: [...new Set([...(team.declinedDuties ?? []), ...skills])] } : team;

/** The fields of a new agent hired for a duty. */
export function dutyFields(team: Directory, duty: Duty, language: Language): Pick<Member, "role" | "skills" | "department" | "managerId"> {
  const officer = officerOf(team)?.id;
  return {
    role: duty.title[language],
    skills: [duty.skill],
    ...(duty.department ? { department: duty.department } : {}),
    ...(duty.reportsToOfficer && officer ? { managerId: officer } : {}),
  };
}
