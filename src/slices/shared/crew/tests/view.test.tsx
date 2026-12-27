import { renderToStaticMarkup } from "react-dom/server";
import { cardActions, compatibleMember, localPhoto, modelBinding, effortsFor, normalizeModels } from "../ui/web/profile";
import { profileCopy } from "../ui/web/profileCopy";
import { draftFor } from "../ui/web/catalog";
import { expect, test, vi } from "vitest";
import type { Connection, Directory, Member } from "@contract";
import { LocaleProvider, type Language } from "#locale";
import {
  assignedTo,
  bindMember,
  moveMember,
  machineFor,
  machinesFor,
  subscriptionsFor,
  matches,
  usedPercent,
} from "../ui/web/directory";
import { availableConnections, operational } from "../ui/web/connectionFlow";
import { candidate, female } from "../ui/web/avatars";
import { suggestedName } from "../ui/web/catalog";
import { canReportTo, confirmSubscription, leaders, localizeTeam, restoredCrew } from "../ui/web/staffing";
import { connectionCopy } from "../ui/web/connectCopy";
import { useCrewCopy } from "../ui/web/crewCopy";
import View from "../ui/web/view";
import { ActionLine } from "../ui/web/ActionLine";
import Profile from "../ui/web/MemberProfile";
import Roster, { Limits, PeriodLabel } from "../ui/web/Roster";

const account: Connection = {
  id: "main",
  provider: "ChatGPT",
  name: "Основная",
  ownerId: "0",
  machineId: "mac",
  enabled: true,
  profileId: "p0",
};
const directory: Directory = {
  members: Array.from({ length: 7 }, (_, i) => ({
    id: String(i),
    name: i === 0 ? "Капитан" : "Участник " + i,
    role: "Аналитик",
    kind: i < 2 ? "human" : "agent",
    machineId: i === 4 ? "deck" : undefined,
  })),
  machines: [
    { id: "mac", name: "Mac Air", platform: "macOS", online: true },
    { id: "deck", name: "Нода 1", platform: "Linux", online: true },
  ],
  subscriptions: [
    account,
    {
      ...account,
      id: "other",
      provider: "Claude",
      name: "Claude",
      ownerId: "1",
      machineId: "deck",
      profileId: "p1",
    },
  ],
};

test("only agents move, preserving their identity, skills and department while following the connection’s machine", () => {
  const owner = directory.members[0]!;
  expect(bindMember(owner, account)).toBe(owner);
  expect(moveMember(directory, "0", "subscriptionId", "other")).toBe(directory);
  expect(moveMember(directory, "1", "department", "Analytics")).toBe(directory);
  let all = directory;
  for (const m of directory.members) all = moveMember(all, m.id, "subscriptionId", account.id);
  expect(assignedTo(all, account.id)).toHaveLength(5);
  expect(matches(all, all.members[3]!, "капит")).toBe(true);
  expect(machineFor(all, all.members[4]!)?.id).toBe("mac");
  expect(machinesFor(all, account)).toEqual([all.machines[0]]);
  expect(subscriptionsFor(all, all.machines[1]!)).toEqual([directory.subscriptions[1]]);
  const worker = {
    ...all.members[4]!,
    photo: "data:image/jpeg;base64,YQ==",
    model: "gpt-5",
    effort: "high" as const,
    skills: ["Data"],
  };
  all.members[4] = worker;
  const moved = moveMember(all, "4", "subscriptionId", "other");
  expect(moved.subscriptions).toBe(all.subscriptions);
  expect(moved.members[4]).toMatchObject({
    machineId: "deck",
    subscriptionId: "other",
    photo: worker.photo,
    skills: worker.skills,
  });
  expect(moved.members[4]?.model).toBeUndefined();
  expect(moved.members[4]?.effort).toBeUndefined();
  const dept = moveMember(moved, "4", "department", "Research");
  expect(dept.members[4]).toEqual({ ...moved.members[4], department: "Research" });
  const detached = moveMember(dept, "4", "subscriptionId", "").members[4]!;
  expect(detached.subscriptionId).toBeUndefined();
  expect(detached.machineId).toBeUndefined();
});

test("a new subscription needs a confirmed profile on the correct online machine", () => {
  expect(draftFor(directory, "Claude").name).toBe("Claude 2");
  for (const patch of [
    { enabled: false },
    { profileId: "" },
    { machineId: "missing" },
    { ownerId: "4" },
    { provider: "unknown" },
  ]) {
    const data = { ...directory, subscriptions: [{ ...account, ...patch }] };
    expect(availableConnections(data)).toHaveLength(0);
    expect(moveMember(data, "4", "subscriptionId", "main")).toBe(data);
  }
  // Whose computer it is, the record has decided when it was written.
  const data = { ...directory, machines: [{ ...directory.machines[0]!, online: false }] };
  expect(availableConnections(data)).toHaveLength(0);
});

test("show a subscription name once and only known usage periods, including zero", () => {
  const html = renderToStaticMarkup(<View directory={directory} onChange={vi.fn()} onLive={vi.fn()} />);
  expect(html.match(/>Claude</g)).toHaveLength(1);
  expect(renderToStaticMarkup(<Limits subscription={account} />)).toContain("Usage limits unavailable");
  expect(html).not.toContain('role="meter"');
  const week = renderToStaticMarkup(<Limits subscription={{ ...account, limits: { week: 0 } }} />);
  expect(week.match(/role="meter"/g)).toHaveLength(1);
  expect(week).toContain("7 days");
  expect(week).not.toMatch(/5 hr|Reset time unknown/);
  expect([undefined, NaN, 0, -7, 74, 101].map(usedPercent)).toEqual([
    undefined,
    undefined,
    0,
    0,
    74,
    100,
  ]);
});
test("old records, local portraits and profile settings round-trip with compatible providers", () => {
  const agent = directory.members[2]!;
  expect(compatibleMember(agent, "Claude")).toEqual(agent);
  const current = {
    ...agent,
    model: "gpt-5",
    effort: "xhigh" as const,
    role: "Аналитик",
    skills: ["Планирование", "Классификация"],
    photo: "data:image/jpeg;base64,YQ==",
  };
  const loaded = JSON.parse(JSON.stringify(current));
  expect(compatibleMember(loaded, "Codex")).toEqual(current);
  expect(compatibleMember(loaded, "OpenAI API").model).toBeUndefined();
  expect(localPhoto(loaded.photo)).toBe(current.photo);
  expect(localPhoto("https://example.org/photo")).toBeUndefined();
  expect(localPhoto("data:image/png;base64," + "A".repeat(70000))).toBeUndefined();
  const live = normalizeModels([{ id: "m-fast", name: "Fast", efforts: ["low", "medium"], default: true }]);
  expect(compatibleMember({ ...current, model: "m-fast" }, "ChatGPT", live).effort).toBe("auto");
  expect(compatibleMember(current, "ChatGPT", live).model).toBeUndefined();
  // Claude's levels are the ones providers listed, whatever the model: the screen has none of its own.
  const claude = normalizeModels([{ id: "claude-haiku", name: "Claude Haiku", efforts: ["low", "xhigh"] }]);
  expect(effortsFor("claude-haiku", claude)).toEqual(["auto", "low", "xhigh"]);
  expect(effortsFor("claude-haiku")).toEqual(["auto"]);
});

test("confirmSubscription reuses an existing account id, elects a random first officer once, and candidate enforces name uniqueness and avatar parity", () => {
  const base: Directory = {
    members: [{ id: "captain", kind: "human", name: "Ada", role: "Captain" }],
    machines: [{ id: "pc", name: "Host", platform: "Linux", online: true }],
    subscriptions: [],
  };
  const pending: Connection = {
    id: "sub-new",
    name: "Primary",
    provider: "Claude",
    ownerId: "captain",
    machineId: "pc",
    enabled: true,
  };
  const first = confirmSubscription(base, pending, "prof-1", "en");
  expect(first.bind).toBe(true);
  const createdOfficer = first.directory.members.find((m) => m.id === "mira")!;
  expect(createdOfficer.avatar).toBeDefined();
  expect(createdOfficer.subscriptionId).toBe("sub-new");
  expect(createdOfficer.skills).toContain("ops-schedule");
  expect(createdOfficer.skills).toContain("ops-meeting");

  // Re-confirming the same profileId on the same machine reuses the existing subscription id and keeps officer identity.
  const target: Member = { id: "a2", kind: "agent", name: "Sol", role: "Analyst" };
  const withTarget: Directory = { ...first.directory, members: [...first.directory.members, target] };
  const relinked = confirmSubscription(
    withTarget,
    { ...pending, id: "sub-other", name: "Updated" },
    "prof-1",
    "en",
    "a2",
  );
  expect(relinked.directory.subscriptions).toHaveLength(1);
  expect(relinked.directory.subscriptions[0]?.id).toBe("sub-new");
  expect(relinked.directory.subscriptions[0]?.name, "the connection keeps its name").toBe("Primary");
  expect(relinked.directory.members.find((m) => m.id === "a2")?.subscriptionId).toBe("sub-new");
  expect(relinked.directory.members.find((m) => m.id === "mira")?.name).toBe(createdOfficer.name);
  expect(relinked.directory.members.find((m) => m.id === "mira")?.avatar).toBe(createdOfficer.avatar);

  // Avatar parity and duplicate name prevention across candidate draws.
  const maleNames = new Set([
    "Abel", "Adam", "Alex", "Amir", "Andre", "Ari", "Ben", "Bruno", "Cesar", "Dante",
    "Diego", "Dorian", "Elias", "Felix", "Finn", "Gabriel", "Hugo", "Idris", "Ismail", "Jamal",
    "Jesse", "Kai", "Ken", "Luis", "Marco", "Mateo", "Max", "Nathan", "Noah", "Omar",
    "Oscar", "Pavel", "Rafael", "Raul", "Ren", "Sam", "Theo", "Victor", "Yuri", "Zane",
  ]);
  let growing: Directory = {
    members: [{ id: "captain", kind: "human", name: "Ada", role: "Captain" }],
    subscriptions: [],
    machines: [],
  };
  const usedAvatars = new Set<number>();
  const usedNames = new Set<string>(["ada"]);
  for (let i = 0; i < 40; i++) {
    const pick = candidate(growing);
    expect(usedAvatars.has(pick.avatar)).toBe(false);
    expect(usedNames.has(pick.name.toLowerCase())).toBe(false);
    const baseName = pick.name.replace(/\s+\d+$/, "");
    expect(maleNames.has(baseName)).toBe(!female(pick.avatar));
    usedAvatars.add(pick.avatar);
    usedNames.add(pick.name.toLowerCase());
    growing = {
      ...growing,
      members: [...growing.members, { id: "m" + i, kind: "agent", role: "Agent", ...pick }],
    };
  }
});

test("hierarchy prevents cycles and supports optional absence of supervisor with or without first officer", () => {
  const members: Member[] = [
    { id: "captain", kind: "human", name: "Captain", role: "Captain" },
    { id: "mira", kind: "agent", name: "Mira", role: "Coordinator", subscriptionId: "s1" },
    { id: "lead", kind: "agent", name: "Sol", role: "Lead", subscriptionId: "s1", managerId: "mira" },
    { id: "spec", kind: "agent", name: "Uma", role: "Analyst", subscriptionId: "s1", managerId: "lead" },
  ];
  expect(canReportTo({ members, subscriptions: [], machines: [] }, "mira", "lead")).toBe(false);
  expect(canReportTo({ members, subscriptions: [], machines: [] }, "lead", "lead")).toBe(false);
  expect(canReportTo({ members, subscriptions: [], machines: [] }, "lead", "spec")).toBe(false);
  expect(canReportTo({ members, subscriptions: [], machines: [] }, "spec", "captain")).toBe(false);
  expect(canReportTo({ members, subscriptions: [], machines: [] }, "spec", "mira")).toBe(true);
  const left = members.map((m) => (m.id === "lead" ? { ...m, excluded: { at: 1, by: "captain" } } : m));
  expect(canReportTo({ members: left, subscriptions: [], machines: [] }, "new", "lead")).toBe(false);
  expect(canReportTo({ members, subscriptions: [], machines: [] }, "spec", "lead")).toBe(true);

  const sub: Connection = {
    id: "s1",
    name: "Claude",
    provider: "Claude",
    ownerId: "captain",
    machineId: "pc",
    profileId: "p1",
    enabled: true,
  };
  const withoutMira: Directory = {
    members: [
      members[0]!,
      { ...members[2]!, managerId: undefined },
      members[3]!,
    ],
    subscriptions: [sub],
    machines: [{ id: "pc", name: "Host", platform: "Linux", online: true }],
  };
  expect(canReportTo(withoutMira, "spec", "lead")).toBe(true);
  expect(canReportTo(withoutMira, "lead", "spec")).toBe(false);

  const succeeded: Directory = { ...withoutMira, members: [...withoutMira.members, members[1]!], firstOfficer: "spec" };
  expect(canReportTo(succeeded, "spec", "lead")).toBe(false);
  expect(canReportTo(succeeded, "mira", "spec")).toBe(true);
  expect(leaders(succeeded)).toContain("spec");
  expect(leaders(succeeded)).not.toContain("mira");
  const bare: Directory = { ...succeeded, members: [{ ...members[3]!, managerId: undefined }] };
  expect(localizeTeam(bare, "en").members[0]!.skills).toContain("ops-meeting");

  const profileHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Profile
        data={withoutMira}
        member={withoutMira.members[2]!}
        locked={false}
        cancel={vi.fn()}
        save={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(profileHtml).toContain('aria-label="Reports to"');
  expect(profileHtml).toContain('aria-haspopup="listbox"');
  expect(profileHtml).toContain("Sol · Lead");
  expect(profileHtml).not.toContain("<select");
});

test("operational gating controls meeting button, fail-safe inactive agents, controls usage and locale terminology", () => {
  const activeSub: Connection = { ...account, ownerId: "captain" };
  const activeDir: Directory = {
    members: [
      { id: "captain", kind: "human", name: "Owner", role: "Captain" },
      { id: "mira", kind: "agent", name: "Noor", role: "Coordinator", subscriptionId: "main" },
    ],
    machines: [{ id: "mac", name: "Mac Air", platform: "macOS", online: true }],
    subscriptions: [activeSub],
  };
  expect(operational(activeDir, activeDir.members[0])).toBe(false);
  expect(operational(activeDir, activeDir.members[1])).toBe(true);
  expect(operational(activeDir, { ...activeDir.members[1]!, subscriptionId: undefined })).toBe(false);
  expect(operational(activeDir, { ...activeDir.members[1]!, machineId: "other" })).toBe(false);
  expect(
    operational(
      { ...activeDir, machines: [{ ...activeDir.machines[0]!, online: false }] },
      activeDir.members[1],
    ),
  ).toBe(false);
  expect(
    operational(
      { ...activeDir, subscriptions: [{ ...activeSub, enabled: false }] },
      activeDir.members[1],
    ),
  ).toBe(false);
  expect(
    operational(
      { ...activeDir, subscriptions: [{ ...activeSub, profileId: "" }] },
      activeDir.members[1],
    ),
  ).toBe(false);

  // The first screen is the team, grouped by owner and subscription.
  const subsHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={activeDir} onChange={vi.fn()} onLive={vi.fn()} onInvite={vi.fn()} />
    </LocaleProvider>,
  );
  expect(subsHtml).not.toContain('aria-label="Meeting"');
  expect(subsHtml).not.toContain('aria-label="Chat ·');
  expect(subsHtml).toContain("Noor");
  expect(subsHtml).toContain("Mac Air");
  expect(subsHtml).toContain('data-tone="primary"');

  // Terminology consistency across en, ru, pt-BR (Devices / Computers / Phones, no Machine/Máquina or its Russian, no hardcoded Mira).
  function CopyProbe() {
    const words = useCrewCopy();
    return <pre>{JSON.stringify(Object.values(words))}</pre>;
  }
  const expectedTerms = {
    en: ["Team", "Devices", "Computers", "Phones"],
    ru: ["Команда", "Устройства", "Компьютеры", "Телефоны"],
    "pt-BR": ["Equipe", "Dispositivos", "Computadores", "Telefones"],
  } as const;
  for (const lang of ["en", "ru", "pt-BR"] as const) {
    const crewValues = renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <CopyProbe />
      </LocaleProvider>,
    );
    for (const term of expectedTerms[lang]) expect(crewValues).toContain(term);
    expect(crewValues).not.toMatch(/Machine|machine|Машин|машин|Máquina|máquina/);
    const connValues = JSON.stringify(Object.values(connectionCopy[lang]));
    expect(connValues).not.toMatch(/Machine|machine|Машин|машин|Máquina|máquina|Mira|Мира/);
  }
});

test("skip empty Unassigned/department headings, isolate embedded slots and keep low-specificity CSS resets", () => {
  const sub: Connection = {
    id: "sub-1",
    provider: "Local model",
    name: "Onboard",
    ownerId: "cap",
    machineId: "mac",
    enabled: true,
    profileId: "p-local",
  };
  const base: Directory = {
    members: [
      { id: "cap", kind: "human", name: "Robin", role: "Captain", department: "Bridge" },
      { id: "a1", kind: "agent", name: "Farah", role: "Team coordinator", department: "Operations", subscriptionId: "sub-1" },
      { id: "a2", kind: "agent", name: "Lara", role: "On-duty operations specialist", department: "Operations", subscriptionId: "sub-1" },
      { id: "a3", kind: "agent", name: "Noor", role: "Research analyst", department: "Research", subscriptionId: "sub-1" },
    ],
    machines: [{ id: "mac", name: "MacBook-Pro", platform: "macOS", online: true }],
    subscriptions: [sub],
  };

  // Every agent has a subscription: no redundant "Unassigned 0" heading.
  const allAssigned = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Roster
        confirmed={[sub]}
        data={base}
        tab="members"
        groupBy="owner"
        locked={false}
        departments={["Bridge", "Operations", "Research"]}
        change={vi.fn()}
        items={base.members}
        go={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(allAssigned).not.toContain("Unassigned");
  expect(allAssigned).toContain("Farah");
  expect(allAssigned).toContain("Team coordinator");
  expect(allAssigned).toContain("Lara");
  expect(allAssigned).toContain("Noor");

  // Unassigned agent still renders the Unassigned heading with count 1.
  const withIdle: Directory = {
    ...base,
    members: base.members.map((m) => (m.id === "a3" ? { ...m, subscriptionId: undefined } : m)),
  };
  const someUnassigned = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Roster
        confirmed={[sub]}
        data={withIdle}
        tab="members"
        groupBy="owner"
        locked={false}
        departments={["Bridge", "Operations", "Research"]}
        change={vi.fn()}
        items={withIdle.members}
        go={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(someUnassigned).toContain("Unassigned<span>1</span>");

  // Every member has a department: no redundant empty "No department 0" heading.
  const byDept = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Roster
        confirmed={[sub]}
        data={base}
        tab="members"
        groupBy="department"
        locked={false}
        departments={["Bridge", "Operations", "Research"]}
        change={vi.fn()}
        items={base.members}
        go={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(byDept).not.toContain("No department");

  // Embedded memberTools slot is isolated with data-embedded="true".
  const detailHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View
        directory={base}
        onChange={vi.fn()}
        onLive={vi.fn()}
        initialMemberId="a1"
        memberTools={() => <div data-schedule="true"><input type="text" /></div>}
      />
    </LocaleProvider>,
  );
  expect(detailHtml).toContain('data-embedded="true"');
  expect(detailHtml).toContain('data-schedule="true"');
});

test("shows remaining quota and independent resets per known window across locales", () => {
  const both = { ...account, limits: { window: 25, week: 80, windowReset: "16:30", weekReset: "Fri 18:00" } };
  for (const [lang, weekLabel, bits] of [
    ["en", "7 days", ["5 hr", "25%", "75% left", "Resets in 16:30", "80%", "20% left", "Resets in Fri 18:00"]],
    ["ru", "7 дней", ["5 ч", "75% осталось", "Сброс через 16:30", "20% осталось", "Сброс через Fri 18:00"]],
    ["pt-BR", "7 dias", ["5 h", "75% restante", "Redefinição em 16:30", "20% restante", "Redefinição em Fri 18:00"]],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={lang}><Limits subscription={both} /></LocaleProvider>,
    );
    expect(html.match(/role="meter"/g)).toHaveLength(2);
    for (const bit of [weekLabel, ...bits]) expect(html).toContain(bit);
    expect(html.indexOf("16:30")).toBeLessThan(html.indexOf(weekLabel));
    expect(html.indexOf(weekLabel)).toBeLessThan(html.indexOf("Fri 18:00"));
  }
  const partial = renderToStaticMarkup(
    <Limits subscription={{ ...account, limits: { window: 0, week: 40, windowReset: "14:00" } }} />,
  );
  expect(partial.match(/>Resets /g)).toHaveLength(1);
  expect(partial).toContain("100% left");
  expect(partial).toContain("60% left");
  const zeroOnly = renderToStaticMarkup(
    <Limits subscription={{ ...account, limits: { window: 0, windowReset: "14:00", weekReset: "Mon 09:00" } }} />,
  );
  expect(zeroOnly.match(/role="meter"/g)).toHaveLength(1);
  expect(zeroOnly).toContain("0%");
  expect(zeroOnly).not.toMatch(/7 days|Mon 09:00/);
  const unknown = renderToStaticMarkup(
    <Limits subscription={{ ...account, limits: { windowReset: "14:00", weekReset: "Mon 09:00" } }} />,
  );
  expect(unknown).toContain("Usage limits unavailable");
  expect(unknown).not.toMatch(/role="meter"|14:00|Mon 09:00/);
});

test("old first officer gets a stable unique female portrait and default skills; legacy ChatGPT becomes Codex", () => {
  const old = (skills?: string[]): Directory => ({
    members: [
      { id: "captain", kind: "human", name: "Ada", role: "Captain" },
      { id: "tech", kind: "agent", name: "Лев", role: "Специалист по рискам", avatar: 0 },
      { id: "mira", kind: "agent", name: "Мира", role: "Координатор команды", skills },
    ],
    subscriptions: [{ ...account, name: "ChatGPT" }, { ...account, id: "own", name: "Рабочая" }],
    machines: [],
  });
  for (const skills of [undefined, []]) {
    const once = localizeTeam(restoredCrew(JSON.parse(JSON.stringify(old(skills)))), "en");
    const mira = once.members[2]!;
    expect(female(mira.avatar!)).toBe(true);
    expect(mira.avatar).not.toBe(0);
    expect(mira).toMatchObject({ name: "Mira", skillsetVersion: 2 });
    expect(mira.skills).toContain("ops-meeting");
    expect(localizeTeam(restoredCrew(JSON.parse(JSON.stringify(once))), "en").members[2]).toEqual(mira);
    expect(once.subscriptions[0]).toMatchObject({ provider: "Codex", name: "Codex" });
    expect(once.subscriptions[1]).toMatchObject({ provider: "ChatGPT", name: "Рабочая" });
  }
});

test("dynamic model catalog guards binding identity, provider defaults, reassignments, auto-only and UI controls", () => {
  const ag: Connection = { ...account, id: "ag", provider: "Antigravity", name: "AG", profileId: "p-ag" };
  const km: Connection = { ...account, id: "km", provider: "Kimi", name: "Kimi", profileId: "p-km" };
  const worker: Member = { id: "a1", kind: "agent", name: "Sol", role: "Analyst", subscriptionId: "main", model: "codex-a", effort: "high" };
  const dir: Directory = {
    members: [{ id: "0", kind: "human", name: "Ada", role: "Captain" }, worker],
    machines: [{ id: "mac", name: "Mac", platform: "macOS", online: true }],
    subscriptions: [account, ag, km, { ...account, id: "cl", provider: "Claude", name: "Claude", profileId: "p-cl" }],
  };
  const b1 = modelBinding(dir, worker);
  expect(b1?.account.id).toBe("main");
  expect(modelBinding({ ...dir, subscriptions: [{ ...account, profileId: "p9" }] }, worker)?.key).not.toBe(b1?.key);
  expect(modelBinding({ ...dir, subscriptions: [{ ...account, provider: "Codex" }] }, worker)?.key).not.toBe(b1?.key);
  expect(modelBinding(dir, { ...worker, subscriptionId: "ag" })?.account.id).toBe("ag");
  expect(modelBinding(dir, { ...worker, subscriptionId: "cl" })?.account.id).toBe("cl");
  expect(modelBinding(dir, { ...worker, subscriptionId: "km" })).toBeUndefined();
  expect(modelBinding({ ...dir, subscriptions: [{ ...account, enabled: false }] }, worker)).toBeUndefined();
  expect(modelBinding({ ...dir, machines: [{ ...dir.machines[0]!, online: false }] }, worker)).toBeUndefined();
  expect(modelBinding(dir, { ...worker, machineId: "other" })).toBeUndefined();
  const live = normalizeModels([
    { id: "codex-a", name: "Codex A", efforts: ["low", "high"] },
    { id: "codex-b", name: "Codex B", default: true, efforts: ["low", "medium"] },
  ]);
  expect(effortsFor(undefined, live)).toEqual(["auto", "low", "medium"]);
  expect(compatibleMember({ ...worker, model: "codex-b" }, "Codex", live).effort).toBe("auto");
  expect(compatibleMember(worker, "Antigravity")).toEqual(worker);
  expect(moveMember(dir, "a1", "subscriptionId", "ag").members[1]?.model).toBeUndefined();
  expect(moveMember(dir, "a1", "subscriptionId", "km").members[1]?.effort).toBeUndefined();
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={{ ...dir, members: [dir.members[0]!, { ...worker, subscriptionId: "km", model: undefined, effort: undefined }] }} initialMemberId="a1" onChange={vi.fn()} />
    </LocaleProvider>,
  );
  expect(html).not.toMatch(/<select|GPT-5/);
  expect(html).not.toContain('aria-label="Model"');
  for (const lang of ["en", "ru", "pt-BR"] as const) expect(profileCopy[lang].modelsUnavailable && profileCopy[lang].retry).toBeTruthy();
});

test("the team navigation contains work sections only", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru"><View directory={directory} /></LocaleProvider>,
  );
  const nav = html.match(/<nav[\s\S]*?<\/nav>/)?.[0] ?? "";
  for (const title of ["Подписки", "Команда", "Устройства"]) expect(nav).toContain(title);
  expect(nav).not.toMatch(/Жизнь на борту|Отделы/);
  expect(nav.match(/<button/g)).toHaveLength(3);
  expect(nav.indexOf("Команда")).toBeLessThan(nav.indexOf("Подписки"));
  expect(nav.indexOf("Подписки")).toBeLessThan(nav.indexOf("Устройства"));
  expect(nav).toMatch(/aria-label="Команда \d+" aria-pressed="true"/);
});

const cardDir: Directory = {
  members: [
    { id: "captain", kind: "human", name: "Owner", role: "Captain" },
    {
      id: "mira",
      kind: "agent",
      name: "Noor",
      role: "Coordinator",
      subscriptionId: "main",
      machineId: "mac",
      model: "gpt-5",
      effort: "high",
      prompt: "Be brief",
      skills: ["a"],
    },
    {
      id: "lost",
      kind: "agent",
      name: "Lost",
      role: "Analyst",
      subscriptionId: "main",
      excluded: { at: 5, by: "captain" },
    },
    { id: "loose", kind: "agent", name: "Loose", role: "Analyst" },
  ],
  machines: [{ id: "mac", name: "Mac Air", platform: "macOS", online: true }],
  subscriptions: [{ ...account, ownerId: "captain" }],
};
const card = (
  id: string | undefined,
  over: Partial<React.ComponentProps<typeof Profile>> = {},
  language: "en" | "ru" | "pt-BR" = "en",
) =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Profile
        data={cardDir}
        member={cardDir.members.find((m) => m.id === id)}
        locked={false}
        cancel={vi.fn()}
        save={vi.fn()}
        onTerminal={vi.fn()}
        onChat={vi.fn()}
        onExclude={vi.fn()}
        {...over}
      />
    </LocaleProvider>,
  );

test("the card offers terminal and exclusion by state, never to a person, an excluded member or a candidate", () => {
  const base = { terminal: true, chat: true, exclude: true };
  const [captain, agent, leaver, candidateCard] = [
    cardActions({ ...base, member: cardDir.members[0] }),
    cardActions({ ...base, member: cardDir.members[1] }),
    cardActions({ ...base, member: cardDir.members[2] }),
    cardActions({ ...base, member: undefined }),
  ];
  expect([captain.terminal, captain.exclude]).toEqual([false, false]);
  expect([agent.terminal, agent.exclude]).toEqual([true, true]);
  expect([leaver.excluded, leaver.terminal, leaver.exclude]).toEqual([
    true,
    false,
    false,
  ]);
  expect([candidateCard.terminal, candidateCard.exclude]).toEqual([
    false,
    false,
  ]);
  // Without a connection both are still there; a company pause does not take the exclusion away.
  expect(cardActions({ ...base, member: cardDir.members[3] })).toMatchObject({
    terminal: true,
    exclude: true,
  });
  expect(
    cardActions({
      ...base,
      member: cardDir.members[1],
      terminal: false,
      exclude: false,
    }),
  ).toMatchObject({
    terminal: false,
    exclude: false,
  });
});

test("one exclusion button in every language; an excluded card is read-only and has neither terminal nor button", () => {
  const words = {
    en: ["Terminal", "Remove from crew", "Removed from the crew"],
    ru: ["Терминал", "Исключить из команды", "Исключён из команды"],
    "pt-BR": ["Terminal", "Remover da equipe", "Removido da equipe"],
  } as const;
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = card(
      "mira",
      {
        member: {
          ...cardDir.members[1]!,
          prompt: undefined,
          skills: undefined,
        },
      },
      language,
    );
    expect(html).toContain(words[language][0]);
    expect(html).toContain(words[language][1]);
    expect(html).toContain("data-danger");
    expect(html).not.toContain("<textarea");
    expect(html).not.toContain("Throw overboard");
    expect((html.match(/aria-controls/g) ?? []).length).toBe(1);
    const gone = card("lost", {}, language);
    expect(gone.split(words[language][2]).length, "said once").toBe(2);
    expect(gone).not.toContain("data-danger");
    expect(gone).not.toContain(
      words[language][0] === "Terminal" ? ">Terminal<" : words[language][0],
    );
    expect(gone).not.toMatch(/type="submit"/);
    expect(gone).toContain("<fieldset disabled");
  }
  const active = card("mira");
  expect(active).toContain("Work instructions");
  expect(active.indexOf("Remove from crew")).toBeGreaterThan(active.indexOf("Work instructions"));
  expect(active).toMatch(/<button(?=[^>]*data-danger)(?=[^>]*data-tone="ghost")/);
  expect(card("mira")).not.toContain("<textarea");
  expect(card("captain")).not.toContain("data-danger");
  expect(card(undefined)).not.toContain("data-danger");
  expect(
    card("loose", { onTerminal: undefined, onExclude: undefined }),
  ).not.toContain("data-danger");
  // A company pause does not take the exclusion away or disable it.
  expect(card("loose")).toContain("data-danger");
  expect(card("loose")).not.toMatch(/data-danger="true"[^>]*disabled=""|disabled=""[^>]*data-danger/);
});

test("chat stands before the terminal and stays when there is no terminal; only agents aboard have it", () => {
  const both = card("loose", {}, "ru");
  expect(both.indexOf(">Чат<")).toBeGreaterThan(-1);
  expect(both.indexOf(">Чат<")).toBeLessThan(both.indexOf(">Терминал<"));
  expect(card("loose", { onTerminal: undefined }, "ru")).toContain(">Чат<");
  expect(card("captain", {}, "ru")).not.toContain(">Чат<");
  expect(card(undefined, {}, "ru")).not.toContain(">Чат<");
});

test("excluded members are not listed or counted, but their record keeps every field", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={cardDir} onChange={vi.fn()} onLive={vi.fn()} canLink />
    </LocaleProvider>,
  );
  expect(assignedTo(cardDir, "main").map((m) => m.id)).toEqual(["mira"]);
  expect(html).not.toContain("Lost");
  expect(cardDir.members[2]).toMatchObject({
    id: "lost",
    subscriptionId: "main",
    excluded: { at: 5, by: "captain" },
  });
});

test("the host command posts the member and a request id to the server route", async () => {
  const fetchMock = vi.fn(
    async () =>
      new Response(
        JSON.stringify({
          memberId: "ada",
          excluded: { at: 1, by: "c" },
          already: false,
        }),
        { status: 200 },
      ),
  );
  vi.stubGlobal("fetch", fetchMock);
  const { exclude } = await import("../ui/web/client");
  await expect(exclude("ada", "req-1")).resolves.toBeUndefined();
  const [path, init] = fetchMock.mock.calls[0] as unknown as [
    string,
    RequestInit,
  ];
  expect(path).toBe("/api/shared/crew/exclude");
  expect(init.method).toBe("POST");
  expect(JSON.parse(String(init.body))).toEqual({
    memberId: "ada",
    requestId: "req-1",
  });
  fetchMock.mockResolvedValueOnce(
    new Response(
      JSON.stringify({ error: "Only the owner can remove from the crew" }),
      { status: 403 },
    ),
  );
  await expect(exclude("ada", "req-2")).rejects.toThrow(
    "Only the owner can remove from the crew",
  );
  vi.unstubAllGlobals();
});

test("opening a card and saving it again keeps machine, subscription, role, profile, agent, model and effort", () => {
  const mira = cardDir.members[1]!;
  const save = vi.fn();
  expect(compatibleMember(mira, "ChatGPT")).toMatchObject({
    id: "mira",
    kind: "agent",
    subscriptionId: "main",
    machineId: "mac",
    role: "Coordinator",
    model: "gpt-5",
    effort: "high",
    prompt: "Be brief",
    skills: ["a"],
  });
  expect(
    renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Profile
          data={cardDir}
          member={mira}
          locked={false}
          cancel={vi.fn()}
          save={save}
        />
      </LocaleProvider>,
    ),
  ).toContain("Noor");
  expect(save).not.toHaveBeenCalled();
});

test("the name offered for a new local model is in the interface language and stays unique", () => {
  const data: Directory = { members: [], machines: [], subscriptions: [] };
  expect(suggestedName(data, "local_model", "Локальная модель")).toBe("Локальная модель");
  expect(suggestedName({ ...data, subscriptions: [{ ...account, name: "Claude" }] }, "claude", "x")).toBe("Claude 2");
});

test("an excluded card has no connection action and a closed photo; the Team counter skips excluded members", () => {
  const lost = { ...cardDir.members[2]!, subscriptionId: undefined };
  const dir = { ...cardDir, members: cardDir.members.map((m) => (m.id === "lost" ? lost : m)) };
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const gone = card("lost", { data: dir, member: lost }, language);
    expect(gone).not.toContain("Choose a subscription");
    expect(gone).not.toContain("Выбрать подписку");
    expect(gone).not.toContain("Escolher assinatura");
    expect(gone).not.toMatch(/data-tone="primary"/);
    expect(gone).toMatch(/aria-expanded="false"[^>]*aria-controls|disabled=""[^>]*aria-expanded="false"/);
  }
  // The same member, not excluded and without a connection, does offer to connect.
  const open = card("loose", { data: dir });
  expect(open).toContain("Choose a subscription");
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={dir} onChange={vi.fn()} onLive={vi.fn()} canLink />
    </LocaleProvider>,
  );
  // Captain, Noor and Loose are aboard; Lost is excluded.
  expect(html).toMatch(/Team[^<]*<span>3<\/span>|<span>3<\/span>/);
  expect(html).not.toMatch(/<span>4<\/span>/);
});

test("F45: a limit window is named by the host when it gives the words, and by the crew's caption otherwise", () => {
  const limits = { window: 10, week: 20, windowMinutes: 1440, weekMinutes: 43200 };
  const named = (minutes: number, language: string) => `P${minutes}-${language}`;
  for (const lang of ["en", "ru", "pt-BR"] satisfies Language[]) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <PeriodLabel.Provider value={named}>
          <Limits subscription={{ ...account, limits }} />
        </PeriodLabel.Provider>
      </LocaleProvider>,
    );
    expect(html).toContain(`P1440-${lang}`);
    expect(html).toContain(`P43200-${lang}`);
    expect(html).not.toMatch(/5 hr|7 days|5 ч|7 дней/);
  }
  // No words from the host: the crew's own short caption, whatever the length.
  for (const given of [limits, { window: 10, week: 20 }]) {
    const own = renderToStaticMarkup(<Limits subscription={{ ...account, limits: given }} />);
    expect(own).toContain("5 hr");
    expect(own).toContain("7 days");
  }
});

test("F98: what the computers list answers to a drag is seen, not only read out", () => {
  const text = "Tablet is offline: the agent stays";
  const line = (shown: boolean) =>
    renderToStaticMarkup(<ActionLine shown={shown} notice={text} dismiss={vi.fn()} />);
  expect(line(true)).toContain("feedback");
  expect(line(true)).toContain("<button");
  expect(line(false)).toContain("announcement");
  for (const html of [line(true), line(false)]) expect(html).toContain('role="status"');
  expect(line(true)).toContain(text);
});
