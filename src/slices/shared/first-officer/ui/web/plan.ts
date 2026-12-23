import type { Brief, Directory, Subgoal, WorkItem } from "@contract";
import { ARCHITECT_SKILL, DUTIES, SOFTWARE_AREA, WATCH_SKILL, dutyOf, openDuties, softwareTeam } from "../../../crew/ui/web";
import {
  fold,
  type Edit,
  type Plan,
} from "./decode";
import { validDifficulty } from "./difficulty";
import { classifyRole, isReservedSkillId, normalizeRoleKey } from "./roles";

export type SkillBlockOption = {
  id: string;
  label: string;
  source?: "catalog" | "project";
};
/** F06 P4: an area of work (a crew profile) the plan may name for a task, handed over by the host. */
export type AreaOption = { id: string; label: string };

/** F54→F55: a department of the plan. Local until the shared `Brief` carries the same field; the host reads it from `onAccept`. */
export type PlanDepartment = { name: string; purpose: string; leadId?: string; taskIds: string[] };
/** `now` holds ids of tasks that may start together with the first one. It never leaves the slice. */
export type PlanBrief = Brief & { departments?: PlanDepartment[]; now?: string[] };

export type Line = { role: "user" | "assistant"; text: string };
export type Discussion = {
  kind: "main" | "child" | "edit";
  parent?: string;
  selected?: Subgoal;
  plan?: PlanBrief;
  draft?: Plan | Edit;
  history?: readonly Line[];
};
export type Locale = "en" | "ru" | "pt-BR";

const key = () => crypto.randomUUID();
// "mira" is a reserved service label and service id. It is never matched
// against a member's real name, so renaming the first officer changes nothing.
const service = "mira";

// Recommended standing duties (crew's table). Only ever proposed.
export const WATCH = WATCH_SKILL;
export const MAX_ROLE_SKILLS = 5;
// A model never names a duty role: the recommendation alone creates it.
const DUTY_ROLE_KEYS = new Set(DUTIES.flatMap((duty) => Object.values(duty.title)).map(normalizeRoleKey));
const isDutyRoleTitle = (key: string) => DUTY_ROLE_KEYS.has(key);
export const isWatch = (r: { skills: readonly string[] }) => dutyOf(r.skills)?.skill === WATCH;
const isActiveAgent = (m: Directory["members"][number]) => m.kind === "agent" && !m.excluded;
const same = (a: Brief["roles"][number], b: Brief["roles"][number]) =>
  normalizeRoleKey(a.role) === normalizeRoleKey(b.role) || (!!dutyOf(a.skills) && dutyOf(a.skills) === dutyOf(b.skills));

export function available(team: Directory) {
  return team.subscriptions.filter(
    (account) =>
      account.enabled &&
      !!account.profileId?.trim() &&
      !!account.machineId &&
      team.machines.some((machine) => machine.online && machine.id === account.machineId),
  );
}
export function preferred(team: Directory) {
  const active = available(team);
  const lead = team.members.find((member) => member.id === service && member.kind === "agent");
  return active.find((account) => account.id === lead?.subscriptionId)?.id ?? active[0]?.id;
}

// Collect safe, non-privileged skill block labels available to this project
// (optional host-provided library + project customSkills already present on
// the directory). Never exposes internal IDs or restricted text.
export function collectSkillLibrary(
  team: Directory,
  library?: readonly SkillBlockOption[],
): SkillBlockOption[] {
  const seen = new Set<string>();
  const out: SkillBlockOption[] = [];
  const push = (id: string, rawLabel: string, source: "catalog" | "project") => {
    const label = rawLabel.normalize("NFC").replace(/\s+/gu, " ").trim();
    if (!label || [...label].length > 48 || isReservedSkillId(label)) return;
    const idKey = fold(id).replace(/\s+/g, "");
    if (
      idKey === WATCH ||
      idKey === ARCHITECT_SKILL ||
      idKey === "ops-schedule" ||
      idKey === "ops-meeting" ||
      idKey.startsWith("mission-") ||
      idKey.startsWith("mission_") ||
      idKey === "goal-discovery"
    ) {
      return;
    }
    const key = fold(label);
    if (seen.has(key)) return;
    seen.add(key);
    out.push({ id: id || key, label, source });
  };
  for (const item of library ?? []) {
    push(item.id, item.label, item.source ?? "catalog");
  }
  for (const member of team.members) {
    if (member.excluded) continue;
    for (const custom of member.customSkills ?? []) {
      push(custom.id, custom.label, "project");
    }
  }
  return out;
}

function buildPlanTask(task: Plan["branches"][number]["tasks"][number], goalId: string, ownerId: string): WorkItem {
  const criteria = task.criteria?.trim();
  return {
    id: key(),
    goalId,
    title: task.title,
    detail: task.detail,
    ownerIds: [ownerId],
    status: "pending",
    ...(validDifficulty(task.difficulty) ? { difficulty: task.difficulty } : {}),
    ...(criteria ? { acceptanceCriteria: criteria } : {}),
  };
}

// F06 P4: the area of work (profile) a task names finds the active agent holding it first; then the role's words.
// An agent on an active account wins over one without.
function activeFinder(team: Directory) {
  const activeAccountIds = new Set(available(team).map((account) => account.id));
  return (roleKey: string, area: string | undefined) => {
    const byArea = area ? team.members.filter((m) => isActiveAgent(m) && !!m.profiles?.includes(area)) : [];
    const candidates = byArea.length
      ? byArea
      : team.members.filter((m) => isActiveAgent(m) && normalizeRoleKey(m.role) === roleKey);
    return (
      candidates.find((m) => !!m.subscriptionId && activeAccountIds.has(m.subscriptionId)) ??
      candidates[0]
    )?.id;
  };
}

/** F06 P4: a new role's areas, once each, beside Brief.roles (whose shape is locked). */
function addArea(roleProfiles: Record<string, string[]>, roleId: string, area: string | undefined) {
  if (!area) return;
  const areas = (roleProfiles[roleId] ??= []);
  if (!areas.includes(area)) areas.push(area);
}

// Local IDs and subscription choices are never controlled by model output.
export function proposal(
  plan: Plan,
  team: Directory,
  locale: Locale = "en",
  library?: readonly SkillBlockOption[],
  // The answer the plan came in: the same answer gives the same ids, so a hire asked twice is one hire.
  seed?: string,
): PlanBrief {
  const named = (name: string) => (seed ? `${seed.replace(/[^a-zA-Z0-9]/g, "").slice(-24)}-${name}` : key());
  const tasks: WorkItem[] = [];
  const roles: Brief["roles"] = [];
  // F06 P4: the areas named for a new role, beside Brief.roles (whose shape is locked), keyed by role id.
  const roleProfiles: Record<string, string[]> = {};
  const subgoals: Subgoal[] = [];
  const subscriptionId = preferred(team);
  const knownSkills = new Map(
    collectSkillLibrary(team, library).map((entry) => [fold(entry.label), entry.label]),
  );
  const findActive = activeFinder(team);
  for (const branch of plan.branches) {
    const sub = { id: named(`s${subgoals.length + 1}`), title: branch.title, reason: branch.reason };
    subgoals.push(sub);
    for (const task of branch.tasks) {
      // A role the words do not place is a role of its own, under its own name.
      const match = classifyRole(task.role);
      const classified = match.kind === "invalid" ? { kind: "specialist" as const, label: task.role, key: normalizeRoleKey(task.role) } : match;
      let id =
        classified.kind === "captain"
          ? "captain"
          : classified.kind === "officer"
            ? service
            : findActive(classified.key, task.area);
      // The duty's own title is no newcomer: the duty is recommended below, its task stays with the officer.
      if (!id && classified.kind === "specialist" && isDutyRoleTitle(classified.key)) id = service;
      if (!id && classified.kind === "specialist") {
        let entry = roles.find((r) => normalizeRoleKey(r.role) === classified.key);
        if (!entry) {
          entry = { id: named(`r${tasks.length + 1}`), role: classified.label, skills: [], subscriptionId };
          roles.push(entry);
        }
        addArea(roleProfiles, entry.id, task.area);
        for (const rawSkill of task.skills) {
          if (entry.skills.length >= MAX_ROLE_SKILLS) break;
          const skill = knownSkills.get(fold(rawSkill)) ?? rawSkill;
          if (!entry.skills.some((s) => fold(s) === fold(skill))) entry.skills.push(skill);
        }
        id = entry.id;
      }
      tasks.push({ ...buildPlanTask(task, sub.id, id!), id: named(`t${tasks.length + 1}`) });
    }
  }
  // Recommendations only: roles without any task, selected by default and freely deselectable.
  // Added to any goal and any revision while nobody holds the duty and the captain has not refused it.
  const software = softwareTeam(team) || plan.branches.some((b) => b.tasks.some((task) => task.area === SOFTWARE_AREA));
  for (const duty of openDuties(team, software)) {
    if (roles.some((r) => dutyOf(r.skills) === duty)) continue;
    roles.push({ id: named(duty.skill), role: duty.title[locale], skills: [duty.skill], subscriptionId });
  }
  const departments = planDepartments(plan, tasks);
  const now = plan.now?.map((n) => tasks[n - 1]!.id);
  return {
    title: plan.title,
    result: plan.result,
    roles,
    tasks,
    subgoals,
    ...(Object.keys(roleProfiles).length ? { roleProfiles } : {}),
    ...(departments ? { departments } : {}),
    ...(now ? { now } : {}),
  };
}

// The model names tasks by their number in the plan. Ids, and the lead (the assignee of one of the department's own
// tasks), come from local code. A captain or a person never leads a department.
function planDepartments(plan: Plan, tasks: readonly WorkItem[]): PlanDepartment[] | undefined {
  if (!plan.departments?.length) return;
  return plan.departments.map((draft) => {
    const owner = draft.lead === undefined ? undefined : tasks[draft.lead - 1]?.ownerIds[0];
    return {
      name: draft.name,
      purpose: draft.purpose,
      ...(owner && owner !== "captain" ? { leadId: owner } : {}),
      taskIds: draft.tasks.map((n) => tasks[n - 1]!.id),
    };
  });
}

export type Launch = { taskId: string; agentId: string };
export type Choices = {
  tasks: Set<string>;
  staff: Set<string>;
  accounts: Map<string, string>;
  skills?: Map<string, string[]>;
  difficulties?: Map<string, number>;
  pending?: boolean;
  failed?: boolean;
};
// Declined tasks and roles stay declined after a revision. The recommended
// specialist is matched by skill, so a locale change cannot reset a refusal,
// and an earlier account, skill or difficulty choice is kept rather than switched.
export function initialChoices(plan: Brief, previous?: Brief, choices?: Choices): Choices {
  const rel = previous && choices ? relate(plan, previous) : undefined;
  const accounts = new Map<string, string>();
  const skills = new Map<string, string[]>();
  const difficulties = new Map<string, number>();
  for (const role of plan.roles) {
    const old = rel?.roles.get(role);
    const id = (old && choices?.accounts.get(old.id)) ?? role.subscriptionId;
    if (id) accounts.set(role.id, id);
    const editedSkills = old ? choices?.skills?.get(old.id) : undefined;
    if (editedSkills) skills.set(role.id, sanitizeEditedSkills(role, editedSkills));
  }
  for (const task of plan.tasks) {
    const old = rel?.tasks.get(task);
    const adjusted = old ? choices?.difficulties?.get(old.id) : undefined;
    if (validDifficulty(adjusted)) {
      difficulties.set(task.id, adjusted);
    }
  }
  return {
    accounts,
    ...(skills.size ? { skills } : {}),
    ...(difficulties.size ? { difficulties } : {}),
    tasks: new Set(
      plan.tasks
        .filter((t) => {
          const old = rel?.tasks.get(t);
          return !old || !!choices?.tasks.has(old.id);
        })
        .map((t) => t.id),
    ),
    staff: new Set(
      plan.roles
        .filter((r) => {
          const old = rel?.roles.get(r);
          return !old || !!choices?.staff.has(old.id);
        })
        .map((r) => r.id),
    ),
  };
}

type Role = Brief["roles"][number];

// Only pairs that are the sole match in both directions are linked.
function link<T>(from: readonly T[], to: readonly T[], eq: (a: T, b: T) => boolean) {
  const out = new Map<T, T>();
  for (const a of from) {
    const hits = to.filter((b) => eq(a, b));
    const hit = hits[0];
    if (hits.length === 1 && hit !== undefined && from.filter((x) => eq(x, hit)).length === 1) out.set(a, hit);
  }
  return out;
}

function relate(plan: Brief, prev: Brief) {
  const branch = (b: Brief, t: WorkItem) => fold(b.subgoals?.find((s) => s.id === t.goalId)?.title ?? "");
  const tasks = link(plan.tasks, prev.tasks, (a, b) => fold(a.title) === fold(b.title));
  const newTasks = plan.tasks.filter((t) => !tasks.has(t));
  const matched = new Set(tasks.values());
  const oldTasks = prev.tasks.filter((t) => !matched.has(t));
  const renamed = link(newTasks, oldTasks, (a, b) => {
    const detail = fold(a.detail ?? "");
    return !!detail && detail === fold(b.detail ?? "") && !!branch(plan, a) && branch(plan, a) === branch(prev, b);
  });
  for (const [a, b] of renamed) tasks.set(a, b);
  // Exact role or on-duty match first; a changed role only via its one shared task.
  const roles = link(plan.roles, prev.roles, same);
  const newRoles = plan.roles.filter((r) => !roles.has(r));
  const assigned = new Set(roles.values());
  const oldRoles = prev.roles.filter((r) => !assigned.has(r));
  const own = (b: Brief, r: Role) => b.tasks.filter((t) => t.ownerIds.includes(r.id));
  const moved = link(newRoles, oldRoles, (a, b) => {
    const x = own(plan, a);
    const y = own(prev, b);
    return x.length === 1 && y.length === 1 && tasks.get(x[0]!) === y[0];
  });
  for (const [a, b] of moved) roles.set(a, b);
  return { tasks, roles };
}

function sanitizeEditedSkills(
  role: Brief["roles"][number],
  edited: readonly string[] | undefined,
): string[] {
  if (!edited) return role.skills;
  const seen = new Set<string>();
  const out: string[] = [];
  const duty = dutyOf(role.skills)?.skill;
  if (duty) {
    seen.add(duty);
    out.push(duty);
  }
  const limit = duty ? MAX_ROLE_SKILLS + 1 : MAX_ROLE_SKILLS;
  for (const raw of edited) {
    if (out.length >= limit) break;
    const label = raw.normalize("NFC").replace(/\s+/gu, " ").trim();
    if (!label || [...label].length > 48 || isReservedSkillId(label)) continue;
    const key = fold(label);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(label);
  }
  return out;
}

export function selectedPlan(
  plan: PlanBrief,
  inclusion: ReadonlySet<string>,
  agents: ReadonlySet<string>,
  accounts?: ReadonlyMap<string, string>,
  roleSkills?: ReadonlyMap<string, readonly string[]>,
  team?: Directory,
  taskDifficulties?: ReadonlyMap<string, number>,
): PlanBrief {
  // An edit explicitly replaces just the title and reason of one existing
  // branch. The host retains all of its assignments, statuses and outputs.
  if (!plan.tasks.length) {
    const { roleProfiles: _none, ...edit } = plan;
    return { ...edit, roles: [] };
  }
  const assignments = new Set(plan.roles.map((r) => r.id));
  const isExcludedAgent = (id: string) =>
    Boolean(
      team &&
        id !== "captain" &&
        id !== service &&
        !assignments.has(id) &&
        team.members.some((m) => m.id === id && m.kind === "agent" && m.excluded),
    );
  const tasks = plan.tasks
    .filter((t) => inclusion.has(t.id))
    .map((task) => {
      const override = taskDifficulties?.get(task.id);
      const difficulty = validDifficulty(override) ? override : task.difficulty;
      const next: WorkItem = {
        ...task,
        ownerIds: [
          ...new Set(
            task.ownerIds.map((id) =>
              (assignments.has(id) && !agents.has(id)) || isExcludedAgent(id) ? service : id,
            ),
          ),
        ],
        status: "pending" as const,
      };
      if (validDifficulty(difficulty)) next.difficulty = difficulty;
      return next;
    });
  const subgoals = plan.subgoals?.filter((sub) => tasks.some((t) => t.goalId === sub.id));
  // A taskless recommended specialist is hired only while its box is checked.
  const roles = plan.roles
    .filter(
      (r) =>
        tasks.some((t) => t.ownerIds.includes(r.id)) ||
        (!!dutyOf(r.skills) && !plan.tasks.some((t) => t.ownerIds.includes(r.id)) && agents.has(r.id)),
    )
    .map((role) => ({
      ...role,
      skills: sanitizeEditedSkills(role, roleSkills?.get(role.id)),
      subscriptionId: accounts?.get(role.id) ?? role.subscriptionId,
    }));
  // A recommendation left unchecked is a refusal: the crew remembers it and it is not proposed again.
  const declinedDuties = plan.roles
    .filter((r) => !agents.has(r.id) && !plan.tasks.some((t) => t.ownerIds.includes(r.id)))
    .flatMap((r) => dutyOf(r.skills)?.skill ?? []);
  // The areas travel only with the roles that are hired.
  const { roleProfiles: named, departments: proposed, now: marked, ...rest } = plan;
  const now = marked?.filter((id) => tasks.some((t) => t.id === id)) ?? [];
  const roleProfiles = Object.fromEntries(Object.entries(named ?? {}).filter(([id]) => roles.some((r) => r.id === id)));
  const departments = keptDepartments(proposed, tasks, roles, (id) => assignments.has(id), isExcludedAgent);
  return {
    ...rest,
    roles,
    tasks,
    subgoals,
    ...(Object.keys(roleProfiles).length ? { roleProfiles } : {}),
    ...(departments.length ? { departments } : {}),
    ...(now.length ? { now } : {}),
    ...(declinedDuties.length ? { declinedDuties } : {}),
  };
}

// A department keeps only the tasks the captain kept and drops out with its last one. Its lead stays only while that
// person is still in the crew: a declined new role or an excluded agent leaves it without a lead, never with the officer.
function keptDepartments(
  proposed: readonly PlanDepartment[] | undefined,
  tasks: readonly WorkItem[],
  roles: Brief["roles"],
  isNewRole: (id: string) => boolean,
  isExcluded: (id: string) => boolean,
): PlanDepartment[] {
  const kept = new Set(tasks.map((t) => t.id));
  const hired = new Set(roles.map((r) => r.id));
  return (proposed ?? []).flatMap(({ leadId, taskIds, ...rest }) => {
    const ids = taskIds.filter((id) => kept.has(id));
    if (!ids.length) return [];
    const stays = leadId && leadId !== "captain" && !isExcluded(leadId) && (!isNewRole(leadId) || hired.has(leadId));
    return [{ ...rest, ...(stays ? { leadId } : {}), taskIds: ids }];
  });
}

// Why nothing will start on approval. The task itself stays pending on the board (F07) for a hand start.
export type Hold = "person" | "resource";
export type FirstTask = { launch: Launch; accountId: string } | { hold: Hold };

// The captain's approval of the proposal is the one consent to start: it covers the task, its assignee and the
// connection shown in the review. There is no second form. `undefined` means there is no task at all.
export function firstTask(plan: Brief, team: Directory): FirstTask | undefined {
  const task = plan.tasks[0];
  return task && startOf(plan, task, team);
}

function startOf(plan: Brief, task: WorkItem, team: Directory): FirstTask {
  const id = task.ownerIds[0];
  if (
    !id ||
    id === "captain" ||
    task.ownerIds.length !== 1 ||
    task.action ||
    task.output ||
    task.status !== "pending"
  )
    return { hold: "person" };
  const existing = team.members.find((m) => m.id === id);
  if (existing && !isActiveAgent(existing)) return { hold: "resource" };
  const subscriptionId = existing
    ? existing.subscriptionId
    : plan.roles.find((role) => role.id === id)?.subscriptionId;
  const account = available(team).find((c) => c.id === subscriptionId);
  if (!account) return { hold: "resource" };
  return { launch: { taskId: task.id, agentId: id }, accountId: account.id };
}

// F54 S1-A: the first task and the ones marked to start at once, in plan order, one per agent. Each is checked like the
// first; the rest stay on the board. With nothing to start, the reason is the first task's own, then "busy".
export type Ready = { launch: Launch; accountId: string };
export function launches(
  plan: PlanBrief,
  team: Directory,
  busyAgentIds: readonly string[],
  canRun: boolean,
): { runs: Ready[]; hold?: Hold | "busy" } {
  const taken = new Set(busyAgentIds);
  const runs: Ready[] = [];
  plan.tasks.forEach((task, index) => {
    if (!canRun || (index && !plan.now?.includes(task.id))) return;
    const start = startOf(plan, task, team);
    if ("hold" in start || taken.has(start.launch.agentId)) return;
    taken.add(start.launch.agentId);
    runs.push(start);
  });
  const first = firstTask(plan, team);
  if (runs.length || !first) return { runs };
  return { runs, hold: "hold" in first ? first.hold : "busy" };
}

// One approval at a time: a second press while the first is in flight sends nothing.
export async function submitOnce<Run>(
  busy: { current: boolean },
  onAccept: (brief: PlanBrief, run?: Run) => Promise<void>,
  brief: PlanBrief,
  run?: Run,
): Promise<boolean> {
  if (busy.current) return false;
  busy.current = true;
  try {
    await onAccept(brief, run);
    return true;
  } finally {
    busy.current = false;
  }
}

/** A host that can start several tasks says which agents are occupied and takes the whole list. */
export type AtOnce = {
  busyAgentIds: readonly string[];
  onAccept: (brief: PlanBrief, runs: readonly Launch[]) => Promise<void>;
};

// The marks stay here: the host gets the plan and, separately, what to start.
export function submitApproval(
  busy: { current: boolean },
  brief: PlanBrief,
  to:
    | { onAccept: (brief: PlanBrief, run?: Launch) => Promise<void>; run?: Launch }
    | { atOnce: AtOnce; runs: readonly Launch[] },
): Promise<boolean> {
  const { now: _marks, ...handed } = brief;
  return "atOnce" in to
    ? submitOnce(busy, (plan, runs?: readonly Launch[]) => to.atOnce.onAccept(plan, runs ?? []), handed, to.runs)
    : submitOnce(busy, to.onAccept, handed, to.run);
}
