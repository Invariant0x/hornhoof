import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory, Member } from "@contract";
import { ARCHITECT_SKILL, DUTIES, WATCH_SKILL, declineDuties, dutyFields, openDuties, vacantDuties } from "../ui/web/duties";
import { draftOf, edit, noEdits } from "../ui/web/draft";
import View from "../ui/web/view";

// F95: the duties a crew put together by hand lacks are recommended, hired or refused from the crew screen.
const agent = (id: string, fields: Partial<Member> = {}): Member => ({ id, name: id, kind: "agent", role: id, subscriptionId: "acc", ...fields });
const team = (extra: Member[] = [agent("mira"), agent("builder", { profiles: ["software"] })]): Directory => ({
  members: [{ id: "captain", name: "Owner", kind: "human", role: "Captain" }, ...extra],
  subscriptions: [{ id: "acc", name: "Main", provider: "Claude", profileId: "p", machineId: "m", ownerId: "captain", enabled: true }],
  machines: [{ id: "m", name: "keel", online: true, platform: "Linux" }],
});
const TRACKER = "ops-task-manager";
const skills = (duties: readonly { skill: string }[]) => duties.map((duty) => duty.skill);
const screen = (data: Directory, onChange?: (next: Directory) => void) =>
  renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View directory={data} onChange={onChange} tab="members" />
    </LocaleProvider>,
  );

test("a crew without the profile wants only the duty employee", () => {
  expect(skills(openDuties(team([agent("mira")])))).toEqual([WATCH_SKILL, TRACKER]);
  expect(skills(openDuties(team()))).toEqual([WATCH_SKILL, ARCHITECT_SKILL, TRACKER]);
});

test("a refusal stops the recommendation and leaves the role to be hired", () => {
  const refused = declineDuties(team(), [WATCH_SKILL]);
  expect(skills(openDuties(refused))).toEqual([ARCHITECT_SKILL, TRACKER]);
  expect(skills(vacantDuties(refused))).toEqual([WATCH_SKILL, ARCHITECT_SKILL, TRACKER]);
});

test("the owner sees one recommendation, a reader and a refused crew see none of it", () => {
  const shown = screen(team(), () => {});
  expect(shown).toContain("Дежурный операционный специалист");
  expect(shown).toContain("Не нужно");
  expect(shown).not.toContain("Проверяющий архитектуры");
  expect(screen(team())).not.toContain("Не нужно");
  expect(screen(declineDuties(team(), [WATCH_SKILL, ARCHITECT_SKILL, TRACKER]), () => {})).not.toContain("Не нужно");
});

test("the crew screen takes the connected repository from the host", () => {
  const hands = declineDuties(team([agent("mira"), agent("two")]), [WATCH_SKILL]);
  const shown = (repositoryConnected: boolean) =>
    renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View directory={hands} onChange={() => {}} tab="members" repositoryConnected={repositoryConnected} />
      </LocaleProvider>,
    );
  expect(shown(true)).toContain("Проверяющий архитектуры");
  expect(shown(false)).not.toContain("Проверяющий архитектуры");
});

test("switching from a duty with department and manager to one without clears both", () => {
  const data = team();
  const watch = DUTIES.find((d) => d.key === "watch")!;
  const architecture = DUTIES.find((d) => d.key === "architecture")!;
  const apply = (initial: Member, kept: typeof noEdits, duty: typeof watch) =>
    edit(initial, kept, { ...draftOf(initial, kept), ...dutyFields(data, duty, "en") });

  const presetInitial: Member = { id: "new", name: "", kind: "agent", ...dutyFields(data, watch, "en") };
  expect(presetInitial.department).toBe("Operations");
  expect(presetInitial.managerId).toBe("mira");
  const fromPreset = draftOf(presetInitial, apply(presetInitial, noEdits, architecture));
  expect(fromPreset.role).toBe(architecture.title.en);
  expect(fromPreset.skills).toEqual([architecture.skill]);
  expect(fromPreset.department).toBeUndefined();
  expect(fromPreset.managerId).toBeUndefined();

  const blankInitial: Member = { id: "new", name: "", kind: "agent", role: "" };
  const pickedWatch = apply(blankInitial, noEdits, watch);
  expect(draftOf(blankInitial, pickedWatch)).toMatchObject({ department: "Operations", managerId: "mira" });
  const switched = draftOf(blankInitial, apply(blankInitial, pickedWatch, architecture));
  expect(switched.role).toBe(architecture.title.en);
  expect(switched.skills).toEqual([architecture.skill]);
  expect(switched.department).toBeUndefined();
  expect(switched.managerId).toBeUndefined();
});
