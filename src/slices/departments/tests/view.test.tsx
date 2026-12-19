import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import DepartmentsView from "../ui/web/view";
import { DepartmentCard } from "../ui/web/DepartmentCard";
import { copy } from "../ui/web/copy";
import type { Department } from "../ui/web/client";

const directory: Directory = {
  members: [
    { id: "captain", kind: "human", name: "Мария", role: "Капитан" },
    { id: "mira", kind: "agent", name: "Мира", role: "Координатор команды", subscriptionId: "s1", department: "Редакция" },
    { id: "former", kind: "agent", name: "Исключённый", role: "Старый агент", excluded: { at: 100, by: "captain" } },
  ],
  subscriptions: [
    { id: "s1", name: "Local model", provider: "Local model", profileId: "p1", machineId: "m1", ownerId: "captain", enabled: true },
  ],
  machines: [{ id: "m1", name: "keel", online: true, platform: "Darwin" }],
};

test("DepartmentsView renders creation form with resourceMode label and excludes excluded members", () => {
  for (const [locale, expected] of [
    ["en", "Departments"],
    ["ru", "Отделы"],
    ["pt-BR", "Departamentos"],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <DepartmentsView directory={directory} owner />
      </LocaleProvider>,
    );
    expect(html).toContain(expected);
    expect(html).toContain(copy[locale].resourceMode);
    expect(html).toContain("Мария");
    expect(html).toContain("Мира");
    expect(html).not.toContain("Исключённый");
  }
});

test("DepartmentsView hides owner creation form for non-owner viewers", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <DepartmentsView directory={directory} owner={false} />
    </LocaleProvider>,
  );
  expect(html).toContain("Отделы");
  expect(html).not.toContain("Создать отдел");
});

test("DepartmentCard disables Move and Run during pause and renders result input and Delete button", () => {
  const dept: Department = {
    id: "d1",
    name: "Ops",
    purpose: "Release ops",
    leadId: "mira",
    resourceMode: "shared",
    workstationState: "active",
    permissions: { canExecute: true, canAssign: true, allowExternal: false, scopes: [] },
    queue: [
      { id: "o1", title: "Build", detail: "", assigneeId: "mira", incompatibleWith: [], status: "queued", createdAt: 1, updatedAt: 1 },
      { id: "o2", title: "Ship", detail: "", assigneeId: "mira", incompatibleWith: [], status: "running", createdAt: 1, updatedAt: 1 },
    ],
    history: [],
    createdAt: 1,
    updatedAt: 1,
  };
  const active = directory.members.filter((m) => !m.excluded);
  const agents = active.filter((m) => m.kind === "agent");
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <DepartmentCard
        dept={dept}
        revision={2}
        owner
        paused
        busy={false}
        members={active}
        allMembers={directory.members}
        agents={agents}
        t={copy.en}
        run={async () => {}}
        apply={() => {}}
        remove={() => {}}
        onMoveMemberDepartment={() => {}}
      />
    </LocaleProvider>,
  );
  expect(html).toMatch(/<button[^>]*disabled[^>]*>Run<\/button>/);
  expect(html).toMatch(/<button[^>]*disabled[^>]*>Move<\/button>/);
  expect(html).toContain(copy.en.resultPlaceholder);
  expect(html).toContain(copy.en.deleteDept);
});
