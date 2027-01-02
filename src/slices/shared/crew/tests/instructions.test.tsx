import type { KeyboardEvent, ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import type { Directory, Member } from "@contract";
import skillCatalog from "../contract/skill-catalog.json";
import { SkillEditor } from "../ui/web/InstructionBase";
import { Persona } from "../ui/web/Persona";
import { profileCopy } from "../ui/web/profileCopy";
import { profileOf, type Profile } from "../ui/web/profiles";
import { agentPrompt, isPrivilegedSkillId } from "../ui/web/skills";
import { choiceOf, setProfile, switchSkill } from "../ui/web/instructions";
import View from "../ui/web/view";

// U2/F06/F46 defect A: the card ends with three rows (Schedule, Inbox, Work instructions). Profiles, skills and the
// general instruction live only inside the instructions row: one base, checkboxes with one search, no second block.
const lara: Member = {
  id: "lara",
  name: "Lara",
  role: "Developer",
  kind: "agent",
  subscriptionId: "link",
  prompt: "Keep it short",
  skills: ["eng-programming", "eng-testing"],
};
const officerSkills = ["mission-dialogue", "mission-scope", "mission-research", "mission-team", "mission-display", "mission-steward", "ops-schedule", "ops-meeting"];
const mira: Member = { id: "mira", name: "Mira", role: "Officer", kind: "agent", subscriptionId: "link", skills: [...officerSkills, "eng-testing"] };
const privileged = skillCatalog.filter((row) => isPrivilegedSkillId(row.id));
const label = (id: string, language: Language = "en") => skillCatalog.find((row) => row.id === id)?.[language][0] ?? id;
/** A catalog profile by id; the test fails at once if the catalog lost it. */
function profile(id: string): Profile {
  const found = profileOf(id);
  if (!found) throw new Error("no profile " + id);
  return found;
}
const name = (id: string, language: Language = "en") => profile(id)[language][0] ?? id;
const coordination = profile("coordination");

const open = (member: Member, { language = "en" as Language, locked = false, officerId = "mira" } = {}) =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Persona member={member} patch={vi.fn()} locked={locked} officerId={officerId} initiallyOpen rulesOpen />
    </LocaleProvider>,
  );
/** The checkbox in front of a name: its attributes, or undefined when the name has no checkbox. */
const box = (html: string, name: string) =>
  new RegExp(`<input type="checkbox"([^>]*)/><b[^>]*></b></i><span>${name.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&")}<`).exec(html)?.[1];

test("the card has no skills block of its own: no base button, no hint, no chips above the three rows", () => {
  const data: Directory = {
    members: [{ id: "captain", name: "Owner", kind: "human", role: "Captain" }, lara],
    subscriptions: [{ id: "link", name: "Primary", provider: "Claude", profileId: "p1", machineId: "pc", ownerId: "captain", enabled: true }],
    machines: [{ id: "pc", name: "Workstation", online: true, platform: "Linux" }],
  };
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={data} onChange={vi.fn()} onLive={vi.fn()} initialMemberId="lara" />
    </LocaleProvider>,
  );
  expect(html).toContain(profileCopy.en.advanced);
  expect(html).not.toContain("Skill base");
  expect(html).not.toContain("The first officer usually forms the skills.");
  expect(html).not.toContain(label("eng-programming"));
  expect(html).not.toContain("<textarea");
});

test("inside the row: one general instruction, one search, every profile and skill a checkbox; nothing in a window", () => {
  const html = open({ ...lara, profiles: ["security"] });
  expect(html.match(/<textarea/g)).toHaveLength(1);
  expect(html).toMatch(/<textarea[^>]*>Keep it short<\/textarea>/);
  expect(html.match(/type="search"/g)).toHaveLength(1);
  expect(html).not.toMatch(/Skill base|role="dialog"|<details/);
  expect(box(html, label("eng-programming"))).toContain('checked=""');
  expect(box(html, label("eng-code-review"))).not.toContain("checked");
  // A profile is the agent's own choice, kept in `profiles`, even when it has no skills of its own.
  expect(box(html, name("security"))).toContain('checked=""');
  expect(box(html, name("software"))).not.toContain("checked");
  // Each profile and skill can be looked at without a window: a native button that says whether it is open.
  expect(html).toMatch(new RegExp(`<button type="button"[^>]*aria-expanded="false"[^>]*aria-label="${profileCopy.en.view} · ${label("eng-programming")}"`));
});

test("every language names the profiles and skills in that language", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = open(lara, { language });
    expect(box(html, label("eng-programming", language)), language).toContain('checked=""');
    expect(box(html, name("software", language)), language).toBeDefined();
    expect(html, language).toContain(profileCopy[language].profiles);
  }
});

test("a profile is one id: checking it copies no skills, and unchecking restores the agent and its prompt exactly", () => {
  const before: Member = { ...lara, customSkills: [{ id: "custom-1", label: "Own", instruction: "Mine." }], skills: [...(lara.skills ?? []), "custom-1"] };
  const on = { ...before, ...setProfile(before, profile("software"), true) };
  expect(on.profiles).toEqual(["software"]);
  expect(on.skills).toEqual(before.skills);
  const off = { ...on, ...setProfile(on, profile("software"), false) };
  expect(off).toEqual(before);
  expect(agentPrompt(off, "en")).toBe(agentPrompt(before, "en"));
  // A profile without skills of its own is a choice like any other.
  expect(setProfile(lara, profile("security"), true)).toEqual({ profiles: ["security"] });
});

test("each chosen profile puts its name and description into the prompt, never twice", () => {
  const [, about] = profile("software").en;
  const prompt = agentPrompt({ ...lara, profiles: ["software", "software", "security"] }, "en");
  expect(prompt.split(about ?? "?")).toHaveLength(2);
  expect(prompt).toContain(profile("security").en[1]);
  // The profile's skills are not copied in.
  expect(prompt).not.toContain(skillCatalog.find((row) => row.id === "eng-code-review")?.en[0] ?? "?");
  expect(prompt.indexOf("Keep it short")).toBeLessThan(prompt.indexOf(about ?? "?"));
});

test("the first officer's coordination is the officer's alone: never offered, found or granted to anyone else", () => {
  const html = open(lara);
  expect(html).not.toContain(coordination.en[0]);
  for (const row of privileged) expect(html, row.id).not.toContain(">" + row.en[0] + "<");
  expect(open(lara, { language: "ru" })).not.toContain(coordination.ru[0]);
  // A search by the profile's name or alias, or a privileged skill's name, finds nothing for an ordinary agent.
  for (const query of [coordination.en[0] ?? "", ...coordination.aliases.en, label("ops-task-watch")]) {
    const found = choiceOf(lara, "en", query, "mira");
    expect(found.profiles.map((p) => p.id), query).not.toContain("coordination");
    expect(found.skills.filter((s) => isPrivilegedSkillId(s.id)), query).toEqual([]);
  }
  // Nothing in the card can grant it: switching a privileged skill or the profile changes nothing.
  expect(switchSkill(lara, "ops-task-watch")).toEqual(lara.skills);
  expect(switchSkill(lara, "mission-team")).toEqual(lara.skills);
  expect(setProfile(lara, coordination, true)).toEqual({ profiles: undefined });
});

test("the coordination follows the place: the successor's card shows it, Mira's no longer does", () => {
  expect(box(open(lara, { officerId: lara.id }), coordination.en[0] ?? "")).toContain('checked=""');
  expect(open(mira, { officerId: lara.id })).not.toContain(coordination.en[0]);
});

test("the officer sees one fixed «Team coordination», not its eight internal roles, and keeps them when the card is edited", () => {
  const html = open(mira);
  expect(box(html, coordination.en[0] ?? "")).toMatch(/checked=""[^>]*disabled=""|disabled=""[^>]*checked=""/);
  for (const id of officerSkills) expect(box(html, label(id)), id).toBeUndefined();
  expect(box(html, label("eng-testing"))).not.toContain("disabled");
  expect(switchSkill(mira, "mission-team")).toEqual(mira.skills);
  expect(setProfile(mira, coordination, false)).toEqual({ profiles: undefined });
  expect(switchSkill(mira, "eng-testing")).toEqual(officerSkills);
});

test("an excluded or paused agent's instructions are read only: the text, the profiles and skills, no controls", () => {
  const html = open({ ...lara, profiles: ["software"] }, { locked: true });
  expect(html).not.toMatch(/<textarea|<input|<button[^>]*aria-label/);
  expect(html).toContain("Keep it short");
  expect(html).toContain(name("software"));
  expect(html).toContain(label("eng-programming"));
  expect(html).not.toContain(label("eng-code-review"));
});

test("Escape inside the inline skill editor closes only the editor without bubbling to the card", () => {
  const edit = vi.fn();
  let shown: ReactElement<{ onKeyDown: (e: KeyboardEvent) => void }> | undefined;
  const Shown = () => {
    shown = SkillEditor({ draft: { label: "Own", instruction: "Rule" }, problem: "", edit, save: vi.fn() }) as typeof shown;
    return null;
  };
  renderToStaticMarkup(<LocaleProvider initial="en"><Shown /></LocaleProvider>);
  const enter = { key: "Enter", stopPropagation: vi.fn(), preventDefault: vi.fn() };
  shown!.props.onKeyDown(enter as unknown as KeyboardEvent);
  expect(edit).not.toHaveBeenCalled();
  expect(enter.stopPropagation).not.toHaveBeenCalled();
  expect(enter.preventDefault).not.toHaveBeenCalled();
  const escape = { key: "Escape", stopPropagation: vi.fn(), preventDefault: vi.fn() };
  shown!.props.onKeyDown(escape as unknown as KeyboardEvent);
  expect(escape.stopPropagation).toHaveBeenCalledTimes(1);
  expect(escape.preventDefault).toHaveBeenCalledTimes(1);
  expect(edit).toHaveBeenCalledTimes(1);
  expect(edit).toHaveBeenCalledWith(undefined);
});
