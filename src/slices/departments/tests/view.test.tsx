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

test("DepartmentCard shows excluded lead as disabled option, disables Run/Reassign by state and permissions, and displays permissions", () => {
  const active = directory.members.filter((m) => !m.excluded);
  const agents = active.filter((m) => m.kind === "agent");
  const restrictedDept: Department = {
    id: "d2",
    name: "Archive",
    purpose: "Read-only archive",
    leadId: "former",
    resourceMode: "dedicated",
    workstationState: "lost",
    permissions: { canExecute: false, canAssign: false, allowExternal: true, scopes: ["docs:read"] },
    queue: [
      { id: "o1", title: "Audit", detail: "", assigneeId: "former", incompatibleWith: [], status: "waiting_reassignment", createdAt: 1, updatedAt: 1 },
    ],
    history: [],
    createdAt: 1,
    updatedAt: 1,
  };

  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const t = copy[locale];
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <DepartmentCard
          dept={restrictedDept}
          revision={1}
          owner
          paused={false}
          busy={false}
          members={active}
          allMembers={directory.members}
          agents={agents}
          t={t}
          run={async () => {}}
          apply={() => {}}
        />
      </LocaleProvider>,
    );
    expect(html).toMatch(/<option value="former" disabled=""[^>]*>Исключённый \(/);
    expect(html).toMatch(new RegExp(`<button[^>]*disabled=""[^>]*>${t.start}</button>`));
    expect(html).toMatch(new RegExp(`<select aria-label="${t.reassign} · Audit"[^>]*disabled=""`));
    expect(html).toContain(t.allowExternal);
    expect(html).toContain("docs:read");
    expect(html).not.toContain(t.canExecute);
    expect(html).not.toContain(t.canAssign);
  }

  // Run is disabled when workstation is lost (even with canExecute: true) and when canExecute is false (even when active).
  const lostOnly = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <DepartmentCard
        dept={{ ...restrictedDept, permissions: { canExecute: true, canAssign: true, allowExternal: false, scopes: [] } }}
        revision={1}
        owner
        paused={false}
        busy={false}
        members={active}
        allMembers={directory.members}
        agents={agents}
        t={copy.en}
        run={async () => {}}
        apply={() => {}}
      />
    </LocaleProvider>,
  );
  expect(lostOnly).toMatch(/<button[^>]*disabled=""[^>]*>Run<\/button>/);
  expect(lostOnly).toContain(copy.en.canExecute);
  expect(lostOnly).toContain(copy.en.canAssign);

  const noExecOnly = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <DepartmentCard
        dept={{ ...restrictedDept, workstationState: "active", permissions: { canExecute: false, canAssign: false, allowExternal: false, scopes: [] } }}
        revision={1}
        owner
        paused={false}
        busy={false}
        members={active}
        allMembers={directory.members}
        agents={agents}
        t={copy.en}
        run={async () => {}}
        apply={() => {}}
      />
    </LocaleProvider>,
  );
  expect(noExecOnly).toMatch(/<button[^>]*disabled=""[^>]*>Run<\/button>/);
  expect(noExecOnly).toContain(copy.en.readOnly);
});
