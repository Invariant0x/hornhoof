import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import type { Brief, Directory, Member } from "@contract";
import { ARCHITECT_SKILL, WATCH_SKILL, declineDuties, openDuties, vacantDuties } from "../ui/web/duties";
import { mergePeople } from "../ui/web/people";
import { staffPlan } from "../ui/web/staffing";
import View from "../ui/web/view";

// F95: the duties a crew put together by hand lacks are recommended, hired or refused from the crew screen.
const agent = (id: string, fields: Partial<Member> = {}): Member => ({ id, name: id, kind: "agent", role: id, subscriptionId: "acc", ...fields });
const team = (extra: Member[] = [agent("mira"), agent("builder", { profiles: ["software"] })]): Directory => ({
  members: [{ id: "captain", name: "Owner", kind: "human", role: "Captain" }, ...extra],
  subscriptions: [{ id: "acc", name: "Main", provider: "Claude", profileId: "p", machineId: "m", ownerId: "captain", enabled: true }],
  machines: [{ id: "m", name: "keel", online: true, platform: "Linux" }],
});
const skills = (duties: readonly { skill: string }[]) => duties.map((duty) => duty.skill);
const screen = (data: Directory, onChange?: (next: Directory) => void) =>
  renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <View directory={data} onChange={onChange} tab="members" />
    </LocaleProvider>,
  );

test("a crew without the profile wants only the duty employee", () => {
  expect(skills(openDuties(team([agent("mira")])))).toEqual([WATCH_SKILL]);
  expect(skills(openDuties(team()))).toEqual([WATCH_SKILL, ARCHITECT_SKILL]);
});

test("a refusal stops the recommendation and leaves the role to be hired", () => {
  const refused = declineDuties(team(), [WATCH_SKILL]);
  expect(skills(openDuties(refused))).toEqual([ARCHITECT_SKILL]);
  expect(skills(vacantDuties(refused))).toEqual([WATCH_SKILL, ARCHITECT_SKILL]);
});

test("the owner sees one recommendation, a reader and a refused crew see none of it", () => {
  const shown = screen(team(), () => {});
  expect(shown).toContain("Дежурный операционный специалист");
  expect(shown).toContain("Не нужно");
  expect(shown).not.toContain("Проверяющий архитектуры");
  expect(screen(team())).not.toContain("Не нужно");
  expect(screen(declineDuties(team(), [WATCH_SKILL, ARCHITECT_SKILL]), () => {})).not.toContain("Не нужно");
});

test("an approved plan records what was refused, and the record survives a reload of the people", () => {
  const brief: Brief = { title: "t", result: "r", tasks: [], roles: [], declinedDuties: [ARCHITECT_SKILL] };
  const saved = staffPlan(team(), brief);
  expect(saved.declinedDuties).toEqual([ARCHITECT_SKILL]);
  const user = { id: "captain", name: "Owner", owner: true };
  const merged = mergePeople(saved, { user, members: [user] } as never);
  expect(merged.declinedDuties).toEqual([ARCHITECT_SKILL]);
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
