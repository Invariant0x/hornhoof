import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import type { Directory } from "@contract";
import DepartmentsView from "../ui/web/view";
import { DepartmentCard } from "../ui/web/DepartmentCard";
import { formatDepartmentEvent, resolveMemberLabel } from "../ui/web/history";
import { copy } from "../ui/web/copy";
import type { Department } from "../ui/web/client";

// The list of `Select` exists only while it is open: a native one shows in static markup what is offered.
vi.mock("#controls", async (original) => ({
  ...(await original<typeof import("#controls")>()),
  Select: (p: import("#controls").SelectProps) => (
    <select aria-label={p["aria-label"]} disabled={p.disabled} defaultValue={p.value}>
      {p.options.map((o) => <option key={o.value} value={o.value} disabled={o.disabled}>{o.label}</option>)}
    </select>
  ),
}));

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

test("DepartmentCard localizes structured history events with real names and never leaks raw UUID or mira", () => {
  const memberUuid = "3fa85f64-5717-4562-b3fc-2c963f66afa6";
  const team: Directory["members"] = [
    { id: "captain", kind: "human", name: "Sofia", role: "Captain" },
    { id: "mira", kind: "agent", name: "Elena", role: "First officer", subscriptionId: "s1" },
    { id: memberUuid, kind: "agent", name: "Marco", role: "Analyst", subscriptionId: "s1" },
  ];
  const active = team.filter((m) => !m.excluded);
  const agents = active.filter((m) => m.kind === "agent");
  const dept: Department = {
    id: "d-hist",
    name: "Operations",
    purpose: "Release tracking",
    leadId: "mira",
    resourceMode: "shared",
    workstationState: "active",
    permissions: { canExecute: true, canAssign: true, allowExternal: false, scopes: [] },
    queue: [
      { id: "o1", title: "Release audit", detail: "", assigneeId: memberUuid, incompatibleWith: [], status: "done", createdAt: 1, updatedAt: 2 },
    ],
    history: [
      {
        id: "e1",
        kind: "created",
        actor: "captain",
        at: 1,
        detail: `Создан отдел «Operations» (ответственный: ${memberUuid})`,
        meta: { departmentName: "Operations", memberId: memberUuid },
      },
      {
        id: "e2",
        kind: "order_added",
        actor: "captain",
        at: 2,
        detail: "Поручение в очереди: «Release audit»",
        meta: { orderTitle: "Release audit" },
      },
      {
        id: "e3",
        kind: "order_started",
        actor: "captain",
        at: 3,
        detail: `Поручение «Release audit» запущено (${memberUuid}) на общем ресурсе`,
        meta: { orderTitle: "Release audit", memberId: memberUuid, resourceMode: "shared" },
      },
      {
        id: "e4",
        kind: "order_completed",
        actor: "captain",
        at: 4,
        detail: "Завершено поручение «Release audit»",
        meta: { orderTitle: "Release audit" },
      },
      {
        id: "e5",
        kind: "lead_changed",
        actor: "captain",
        at: 5,
        detail: `Смена ответственного: ${memberUuid} → mira`,
        meta: { fromMemberId: memberUuid, toMemberId: "mira" },
      },
      {
        id: "e6",
        kind: "workstation_lost",
        actor: "captain",
        at: 6,
        detail: "Рабочее место потеряно: в ожидании переназначения 1",
        meta: { count: 1 },
      },
      {
        id: "e7",
        kind: "workstation_restored",
        actor: "captain",
        at: 7,
        detail: "Рабочее место восстановлено; очередь готова к продолжению",
      },
      {
        id: "e8",
        kind: "order_reassigned",
        actor: "captain",
        at: 8,
        detail: `Переназначено поручение «Release audit»: ${memberUuid} → mira`,
        meta: { orderTitle: "Release audit", fromMemberId: memberUuid, toMemberId: "mira" },
      },
    ],
    createdAt: 1,
    updatedAt: 8,
  };

  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <DepartmentCard
          dept={dept}
          revision={8}
          owner
          paused={false}
          busy={false}
          members={active}
          allMembers={team}
          agents={agents}
          t={copy[locale]}
          run={async () => {}}
          apply={() => {}}
        />
      </LocaleProvider>,
    );
    const visibleText = html.replaceAll(/\svalue="[^"]*"/g, "");
    expect(visibleText).toContain("Marco");
    expect(visibleText).toContain("Elena");
    expect(visibleText).not.toMatch(/\bmira\b/i);
    expect(visibleText).not.toContain(memberUuid);
    const historyBlock = html.match(/<ul[^>]*>.*<\/ul>/s)?.[0] ?? "";
    expect(historyBlock.length).toBeGreaterThan(0);
    expect(historyBlock).not.toContain(memberUuid);
    expect(historyBlock).not.toMatch(/\bmira\b/i);
    expect(historyBlock).toContain("Marco");
    expect(historyBlock).toContain("Elena");
    if (locale !== "ru") {
      expect(historyBlock).not.toMatch(/[А-Яа-яЁё]/);
    }
    // Check all 8 structured events directly (slice(-6) hides the first 2 in the card).
    for (const ev of dept.history) {
      const line = formatDepartmentEvent(ev, team, copy[locale]);
      expect(line).not.toContain(memberUuid);
      expect(line).not.toMatch(/\bmira\b/i);
      if (locale !== "ru") {
        expect(line).not.toMatch(/[А-Яа-яЁё]/);
      }
    }
  }
});

test("DepartmentCard localizes legacy events without meta and uses safe fallbacks for missing members and unknown kinds", () => {
  const missingUuid = "9b1deb4d-3b7d-4bad-9bdd-2b0d7b3dcb6d";
  const dept: Department = {
    id: "d-legacy",
    name: "Archive",
    purpose: "",
    leadId: missingUuid,
    resourceMode: "dedicated",
    workstationState: "active",
    permissions: { canExecute: true, canAssign: true, allowExternal: false, scopes: [] },
    queue: [
      { id: "o1", title: "Audit", detail: "", assigneeId: missingUuid, incompatibleWith: [], status: "queued", createdAt: 1, updatedAt: 1 },
    ],
    history: [
      {
        id: "l1",
        kind: "created",
        actor: "captain",
        at: 1,
        detail: `Создан отдел «Archive» (ответственный: ${missingUuid})`,
      },
      {
        id: "l2",
        kind: "lead_changed",
        actor: "captain",
        at: 2,
        detail: "Смена ответственного: captain → mira",
      },
      {
        id: "l3",
        kind: "order_started",
        actor: "captain",
        at: 3,
        detail: `Поручение «Audit» запущено (${missingUuid}) на выделенном посту`,
      },
      {
        id: "l4",
        kind: "unknown_future_event",
        actor: "captain",
        at: 4,
        detail: `Служебное событие ${missingUuid} mira`,
      },
    ],
    createdAt: 1,
    updatedAt: 4,
  };

  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <DepartmentCard
          dept={dept}
          revision={4}
          owner
          paused={false}
          busy={false}
          members={[]}
          allMembers={[]}
          agents={[]}
          t={copy[locale]}
          run={async () => {}}
          apply={() => {}}
        />
      </LocaleProvider>,
    );
    const historyBlock = html.match(/<ul[^>]*>.*<\/ul>/s)?.[0] ?? "";
    expect(historyBlock).not.toContain(missingUuid);
    expect(historyBlock).not.toMatch(/\bmira\b/i);
    if (locale !== "ru") {
      expect(historyBlock).not.toMatch(/[А-Яа-яЁё]/);
    }
    expect(html).not.toContain(`Assignee: ${missingUuid}`);
    const t = copy[locale];
    expect(historyBlock).toContain(t.captainFallback);
    expect(historyBlock).toContain(t.officerFallback);
    expect(historyBlock).toContain(t.memberFallback);
    expect(historyBlock).toContain(t.historyEventFallback);
    expect(resolveMemberLabel("не назначен", [], t)).toBe(t.unassigned);
    expect(resolveMemberLabel(missingUuid, [], t)).toBe(t.memberFallback);
    expect(resolveMemberLabel("mira", [], t)).toBe(t.officerFallback);
    expect(resolveMemberLabel("captain", [], t)).toBe(t.captainFallback);

    // Verify all remaining legacy event formats without meta.
    const legacyEvents: Department["history"] = [
      { id: "o1", kind: "order_added", actor: "captain", at: 1, detail: "Поручение в очереди: «Ship»" },
      { id: "o2", kind: "order_added", actor: "captain", at: 2, detail: "Добавлено поручение «Verify»" },
      { id: "o3", kind: "order_completed", actor: "captain", at: 3, detail: "Завершено поручение «Ship»" },
      { id: "o4", kind: "workstation_lost", actor: "captain", at: 4, detail: "Рабочее место потеряно: в ожидании переназначения 2" },
      { id: "o5", kind: "workstation_restored", actor: "captain", at: 5, detail: "Рабочее место восстановлено; очередь готова к продолжению" },
      { id: "o6", kind: "order_reassigned", actor: "captain", at: 6, detail: `Переназначено поручение «Ship»: ${missingUuid} → mira` },
    ];
    for (const ev of legacyEvents) {
      const line = formatDepartmentEvent(ev, [], t);
      expect(line).not.toContain(missingUuid);
      expect(line).not.toMatch(/\bmira\b/i);
      if (locale !== "ru") {
        expect(line).not.toMatch(/[А-Яа-яЁё]/);
      }
    }
  }
});

test("DepartmentCard lists the department's repositories without secrets; only the owner may add, change or remove them", () => {
  const dept: Department = {
    id: "d3",
    name: "Dev",
    purpose: "",
    resourceMode: "shared",
    workstationState: "active",
    permissions: { canExecute: true, canAssign: true, allowExternal: false, scopes: [] },
    queue: [],
    repositories: [
      { id: "repo-1", name: "Shop", url: "https://github.com/acme/shop.git", branch: "develop", folder: "shop", createdAt: 1, updatedAt: 1 },
    ],
    history: [
      { id: "ev-1", kind: "repository_added", actor: "captain", at: 1, detail: "", meta: { repositoryName: "Shop", branch: "develop" } },
    ],
    createdAt: 1,
    updatedAt: 1,
  };
  const render = (owner: boolean, locale: "en" | "ru" | "pt-BR" = "en") =>
    renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <DepartmentCard
          dept={dept}
          revision={4}
          owner={owner}
          paused={false}
          busy={false}
          members={[]}
          agents={[]}
          t={copy[locale]}
          run={async () => {}}
          apply={() => {}}
        />
      </LocaleProvider>,
    );
  const asOwner = render(true);
  expect(asOwner).toContain(copy.en.repositories);
  expect(asOwner).toContain("https://github.com/acme/shop.git");
  expect(asOwner).toContain("develop");
  expect(asOwner).toContain(copy.en.addRepository);
  expect(asOwner).toContain(copy.en.removeRepository);
  expect(asOwner).not.toMatch(/type="password"/);
  const asMember = render(false, "ru");
  expect(asMember).toContain(copy.ru.repositories);
  expect(asMember).toContain("https://github.com/acme/shop.git");
  expect(asMember).not.toContain(copy.ru.addRepository);
  expect(asMember).not.toContain(copy.ru.removeRepository);
  // A department written before repositories renders with the empty note.
  const legacy = renderToStaticMarkup(
    <LocaleProvider initial="pt-BR">
      <DepartmentCard
        dept={{ ...dept, repositories: undefined, history: [] }}
        revision={1}
        owner={false}
        paused={false}
        busy={false}
        members={[]}
        agents={[]}
        t={copy["pt-BR"]}
        run={async () => {}}
        apply={() => {}}
      />
    </LocaleProvider>,
  );
  expect(legacy).toContain(copy["pt-BR"].repositoriesEmpty);
  expect(formatDepartmentEvent(dept.history[0]!, [], copy.ru)).toBe("Добавлен репозиторий «Shop» (базовая ветка develop)");
});
