import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Member, Directory } from "@contract";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";
import { agentPrompt, skillIds, listSkills, skillLibraryOptions } from "../ui/web/skills";
import { agentContext, galleryCast, localizeTeam, officer, staffPlan } from "../ui/web/staffing";

const member: Member = {
  id: "mira",
  kind: "agent",
  role: "First officer",
  name: "Mira",
  prompt: "Use clear language.",
  skills: ["Планирование", "ops-work-planning", "custom-27"],
  customSkills: [{ id: "custom-27", label: "Check list", instruction: "Read the brief first." }],
};

test("the agent receives built-in instructions in English and keeps the user's language for replies", () => {
  const instructions = agentContext({ ...member, prompt: "Короткие ответы" }, "ru");
  expect(instructions).toContain("Work planning");
  expect(instructions).not.toContain("Планирование");
  expect(instructions).toContain("Короткие ответы");
  expect(instructions).toContain("locale ru");
});

test("legacy labels and IDs resolve to one instruction, disabled skills stay stored", () => {
  const ids = skillIds(member);
  expect(ids).toEqual(["ops-work-planning", "custom-27"]);
  const en = agentPrompt(member, "en");
  expect(en).toContain("Use clear language.");
  expect(en).toContain("Read the brief first.");
  expect(en.match(/Work planning/g)).toHaveLength(1);
  expect(agentPrompt(member, "ru")).toContain("Планирование");
  expect(agentPrompt(member, "pt-BR")).not.toContain("Планирование");
  const disabled = { ...member, skills: [ids[0]!] };
  expect(agentPrompt(disabled, "en")).not.toContain("Read the brief first.");
  expect(listSkills(disabled, "en").find((s) => s.id === "custom-27")).toBeDefined();
});

test("installed agent settings stay minimal until an enabled profile on an online machine exists", () => {
  const data: Directory = {
    members: [{ id: "captain", name: "Owner", kind: "human", role: "Captain" }, member],
    subscriptions: [],
    machines: [{ id: "installation", name: "Workstation", online: true, platform: "Linux" }],
  };
  const render = () =>
    renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View directory={data} onChange={vi.fn()} onLive={vi.fn()} initialMemberId="mira" />
      </LocaleProvider>,
    );
  expect(render()).toContain("Connect a subscription");
  data.subscriptions = [
    {
      id: "link",
      name: "Primary",
      provider: "Claude",
      profileId: "p1",
      machineId: "installation",
      ownerId: "captain",
      enabled: true,
    },
  ];
  expect(render()).toContain("Choose a subscription");
  data.members[1] = { ...member, subscriptionId: "link" };
  const open = render();
  expect(open).toContain("Work instructions");
  // The instructions stay folded, and the skills live only inside them (defect A): none shows under the model.
  expect(open).not.toMatch(/General instructions/);
  expect(open).not.toContain("Work planning");
  expect(open).not.toMatch(/[А-ЯЁа-яё]|Demo/);
  data.machines[0]!.online = false;
  expect(render()).not.toMatch(/General instructions|Reasoning effort|Skills|Current task/);
});

test("only agents are movable and installed subscription rows have no assignment form", () => {
  const directory: Directory = {
    members: [
      { id: "captain", kind: "human", name: "Owner", role: "Captain" },
      { ...member, subscriptionId: "s" },
    ],
    subscriptions: [
      {
        id: "s",
        name: "Account",
        machineId: "pc",
        provider: "Claude",
        ownerId: "captain",
        profileId: "p11",
        enabled: true,
      },
    ],
    machines: [{ id: "pc", name: "Host", online: true, platform: "Linux" }],
  };
  const html = renderToStaticMarkup(<View directory={directory} onChange={vi.fn()} onLive={vi.fn()} />);
  expect(html.match(/draggable="true"/g)).toHaveLength(1);
  expect(html).toContain("Change subscription · Mira");
  expect(html).not.toMatch(/checkbox|Change subscription · Owner|Demo|[А-ЯЁа-яё]/);
});

test("operations prompt blocks are selectable, multilingual and independent", () => {
  const base: Member = { id: "ops", kind: "agent", name: "Iris", role: "Operator" };
  const ids = ["ops-task-watch", "ops-schedule", "ops-meeting"] as const;
  for (const lang of ["en", "ru", "pt-BR"] as const) {
    const listed = listSkills(base, lang);
    for (const id of ids) {
      const entry = listed.find((s) => s.id === id);
      expect(entry).toBeDefined();
      expect(entry?.group).toBe("operations");
      expect(entry?.label.trim().length).toBeGreaterThan(0);
      expect(entry?.instruction.trim().length).toBeGreaterThan(20);
    }
  }
  const watchOnly = agentPrompt({ ...base, skills: ["ops-task-watch"] }, "en");
  expect(watchOnly).toMatch(/10-minute/i);
  expect(watchOnly).toMatch(/actual incidents/i);
  expect(watchOnly).toMatch(/automated trades/i);
  expect(watchOnly).not.toContain("Work schedule");
  expect(watchOnly).not.toContain("Team meetings");

  const scheduleOnly = agentPrompt({ ...base, skills: ["ops-schedule"] }, "en");
  expect(scheduleOnly).toMatch(/schedule/i);
  expect(scheduleOnly).toMatch(/pause/i);

  const meetingOnly = agentPrompt({ ...base, skills: ["ops-meeting"] }, "en");
  expect(meetingOnly).toMatch(/invitees/i);
  expect(meetingOnly).toMatch(/context only/i);
  expect(meetingOnly).toMatch(/direct messages/i);
});

test("officer defaults include ops-schedule and ops-meeting, migrations preserve user edits, and galleryCast stays intact", () => {
  const team: Directory = {
    members: [{ id: "captain", kind: "human", name: "Ada", role: "Captain" }],
    subscriptions: [],
    machines: [],
  };
  const created = officer("en", team);
  expect(created.id).toBe("mira");
  expect(created.avatar).toBeGreaterThanOrEqual(0);
  expect(created.avatar).toBeLessThan(100);
  expect(created.name).not.toBe("Ada");
  expect(created.skillsetVersion).toBe(2);
  expect(created.skills).toContain("ops-schedule");
  expect(created.skills).toContain("ops-meeting");
  expect(created.skills).toContain("mission-dialogue");

  const v1Default: Member = {
    id: "mira",
    kind: "agent",
    name: "Noor",
    avatar: 4,
    role: "Team coordinator",
    skillsetVersion: 1,
    skills: [
      "mission-dialogue",
      "mission-scope",
      "mission-research",
      "mission-team",
      "mission-display",
      "mission-steward",
    ],
  };
  const migratedV1 = localizeTeam({ ...team, members: [team.members[0]!, v1Default] }, "en").members[1]!;
  expect(migratedV1.skillsetVersion).toBe(2);
  expect(migratedV1.skills).toContain("ops-schedule");
  expect(migratedV1.skills).toContain("ops-meeting");
  expect(migratedV1.name).toBe("Noor");
  expect(migratedV1.avatar).toBe(4);

  const legacyDefault: Member = {
    id: "mira",
    kind: "agent",
    name: "Мира",
    role: "Координатор команды",
    skills: ["Планирование", "Координация", "Контроль качества"],
  };
  const migratedLegacy = localizeTeam({ ...team, members: [team.members[0]!, legacyDefault] }, "en").members[1]!;
  expect(migratedLegacy.skillsetVersion).toBe(2);
  expect(migratedLegacy.skills).toContain("ops-schedule");
  expect(migratedLegacy.skills).toContain("ops-meeting");

  const customizedV1: Member = {
    ...v1Default,
    prompt: "Keep reports under 5 lines.",
  };
  const keptPrompt = localizeTeam({ ...team, members: [team.members[0]!, customizedV1] }, "en").members[1]!;
  expect(keptPrompt.skillsetVersion).toBe(1);
  expect(keptPrompt.skills).not.toContain("ops-schedule");
  expect(keptPrompt.prompt).toBe("Keep reports under 5 lines.");

  const customizedV2: Member = {
    ...migratedV1,
    skills: migratedV1.skills!.filter((id) => id !== "ops-meeting"),
  };
  const keptRemoval = localizeTeam({ ...team, members: [team.members[0]!, customizedV2] }, "en").members[1]!;
  expect(keptRemoval.skills).not.toContain("ops-meeting");

  const cast = galleryCast("en");
  expect(cast.members).toHaveLength(6);
  expect(cast.subscriptions).toHaveLength(0);
  expect(cast.machines).toHaveLength(0);
});

test("memberTools mounts outside the editable form only for active connected agents, without showing personal budget", () => {
  const data: Directory = {
    members: [
      { id: "captain", name: "Owner", kind: "human", role: "Captain" },
      { ...member, subscriptionId: "link" },
    ],
    subscriptions: [
      {
        id: "link",
        name: "Primary",
        provider: "Claude",
        profileId: "p1",
        machineId: "pc",
        ownerId: "captain",
        enabled: true,
        limits: { window: 45, week: 70 },
      },
    ],
    machines: [{ id: "pc", name: "Workstation", online: true, platform: "Linux" }],
  };
  const tools = vi.fn((m: Member) => <form data-tools={m.id}><button type="button">Manage {m.name}</button></form>);
  const activeHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={data} onChange={vi.fn()} onLive={vi.fn()} initialMemberId="mira" memberTools={tools} />
    </LocaleProvider>,
  );
  expect(tools).toHaveBeenCalledTimes(1);
  expect(activeHtml).toContain('data-tools="mira"');
  expect(activeHtml).not.toContain('role="meter"');
  // Management panel must be separate from the editable profile form (no nested <form>).
  const formEnd = activeHtml.indexOf("</form>");
  const toolsStart = activeHtml.indexOf('data-tools="mira"');
  expect(formEnd).toBeGreaterThan(-1);
  expect(toolsStart).toBeGreaterThan(formEnd);

  // The inbox must remain accessible while the assigned computer is offline.
  tools.mockClear();
  const offline: Directory = {
    ...data,
    machines: [{ ...data.machines[0]!, online: false }],
  };
  const offlineHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={offline} onChange={vi.fn()} onLive={vi.fn()} initialMemberId="mira" memberTools={tools} />
    </LocaleProvider>,
  );
  expect(tools).toHaveBeenCalledTimes(1);
  expect(offlineHtml).toContain('data-tools="mira"');
  tools.mockClear();

  // Human profile never receives agent management tools.
  const humanHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View directory={data} onChange={vi.fn()} onLive={vi.fn()} initialMemberId="captain" memberTools={tools} />
    </LocaleProvider>,
  );
  expect(tools).not.toHaveBeenCalled();
  expect(humanHtml).not.toContain("data-tools=");
});

test("personality is opt-in on an agent profile and absent from a human account", () => {
  const data: Directory = {
    members: [{ id: "captain", name: "Owner", kind: "human", role: "Captain" }, member],
    subscriptions: [],
    machines: [],
  };
  const life = vi.fn((m: Member) => <div data-life={m.id}>Patience</div>);
  for (const id of ["captain", "mira"]) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <View directory={data} onChange={vi.fn()} onLive={vi.fn()} initialMemberId={id} memberLife={life} />
      </LocaleProvider>,
    );
    expect(html).not.toContain("Patience");
    if (id === "mira") expect(html).toContain("Personality");
    else expect(html).not.toContain("Personality");
  }
  expect(life).toHaveBeenCalledTimes(1);
});

test("the market skills stay in the library as plain instruction text: no rights, no preset actions", () => {
  const ids = listSkills({ ...member, skills: [], customSkills: [] }, "en")
    .filter((s) => s.group === "markets")
    .map((s) => s.id);
  expect(ids).toHaveLength(12);
  for (const language of ["en", "ru", "pt-BR"] as const) {
    for (const id of ids) {
      const entry = listSkills({ ...member, skills: [id], customSkills: [] }, language).find((s) => s.id === id)!;
      // Only these fields exist: a skill is a label and an instruction, never an action, an account or a permission.
      expect(Object.keys(entry).sort()).toEqual(["group", "id", "instruction", "label", "search"]);
      const prompt = agentPrompt({ ...member, prompt: "", skills: [id], customSkills: [] }, language);
      expect(prompt).toContain(entry.instruction);
      expect(prompt).not.toMatch(/https?:\/\/|api[_ -]?key|password|пароль/i);
    }
  }
  // A person who already has such a skill keeps it, and may still create their own.
  const kept = { ...member, skills: ["markets-strategy-check"], customSkills: [] };
  expect(skillIds(kept)).toEqual(["markets-strategy-check"]);
});

test("F54 hiring assigns selected catalog and project skill blocks without granting privileged rights or mutating existing crew", () => {
  const catalogOptions = skillLibraryOptions("ru");
  expect(catalogOptions.some((o) => o.id === "ops-technical-documentation" && o.label === "Техническая документация")).toBe(true);
  expect(catalogOptions.some((o) => o.id === "user-research")).toBe(true);
  expect(catalogOptions.some((o) => ["ops-task-watch", "ops-schedule", "ops-meeting", "mission-dialogue"].includes(o.id))).toBe(false);

  const base: Directory = {
    members: [
      { id: "captain", name: "Мария", kind: "human", role: "Капитан" },
      { ...member, subscriptionId: "sub-1" },
    ],
    subscriptions: [
      {
        id: "sub-1",
        name: "Local model",
        provider: "Local model",
        profileId: "p-local",
        machineId: "m-1",
        ownerId: "captain",
        enabled: true,
      },
    ],
    machines: [{ id: "m-1", name: "keel", online: true, platform: "Darwin" }],
  };

  const hired = staffPlan(
    base,
    {
      title: "Запуск справочника",
      result: "Готовый справочник",
      roles: [
        {
          id: "role-editor",
          role: "Технический редактор",
          skills: [
            "Техническая документация",
            "Check list",
            "Регламент проекта",
            "ops-schedule",
            "ops-meeting",
            "mission-dialogue",
            "sys-admin-root",
            "admin",
            "data-viz",
            "ops:root",
          ],
          subscriptionId: "sub-1",
        },
        {
          id: "role-watch",
          role: "Дежурный операционный специалист",
          skills: ["ops-task-watch"],
          subscriptionId: "sub-1",
        },
      ],
      tasks: [],
    },
    [{ id: "project-reglament", label: "Регламент проекта", source: "project", instruction: "Сверяй термины по глоссарию." }],
  );

  // Existing people and subscriptions remain untouched.
  expect(hired.subscriptions).toEqual(base.subscriptions);
  expect(hired.members[0]).toEqual(base.members[0]);
  expect(hired.members[1]).toEqual(base.members[1]);

  const editor = hired.members.find((m) => m.id === "role-editor")!;
  expect(editor.subscriptionId).toBe("sub-1");
  expect(editor.skills).toEqual(["ops-technical-documentation", "custom-27", "project-reglament"]);
  expect(editor.customSkills?.map((c) => c.id)).toEqual(["custom-27", "project-reglament"]);
  // Privileged and arbitrary raw IDs never grant rights or enter the profile.
  expect(editor.skills).not.toContain("ops-schedule");
  expect(editor.skills).not.toContain("ops-meeting");
  expect(editor.skills).not.toContain("mission-dialogue");
  expect(editor.skills).not.toContain("sys-admin-root");
  expect(editor.skills).not.toContain("admin");
  expect(editor.skills).not.toContain("data-viz");
  expect(editor.skills).not.toContain("ops:root");

  const compiled = agentPrompt(editor, "ru");
  expect(compiled).toContain("Техническая документация");
  expect(compiled).toContain("Read the brief first.");
  expect(compiled).toContain("Сверяй термины по глоссарию.");

  const watch = hired.members.find((m) => m.id === "role-watch")!;
  expect(watch.skills).toEqual(["ops-task-watch"]);
  expect(watch.department).toBe("Operations");
});
