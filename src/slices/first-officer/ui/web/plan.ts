import type { Brief, Directory, Subgoal, WorkItem } from "@contract";
import { ProposalError, fold, restricted, type Edit, type Plan, type ProposalIssue } from "./decode";
import { classifyRole, isReservedSkillId, normalizeRoleKey } from "./roles";

export type SkillBlockOption = {
  id: string;
  label: string;
  source?: "catalog" | "project";
};

export type Line = { role: "user" | "assistant"; text: string };
export type Discussion = {
  kind: "main" | "child" | "edit";
  parent?: string;
  selected?: Subgoal;
  plan?: Brief;
  draft?: Plan | Edit;
  history?: readonly Line[];
  repair?: ProposalIssue;
};
export type Locale = "en" | "ru" | "pt-BR";

const key = () => crypto.randomUUID();
// "mira" is a reserved service label and service id. It is never matched
// against a member's real name, so renaming the first officer changes nothing.
const service = "mira";

// Recommended on-duty operations specialist. Only ever proposed.
export const WATCH = "ops-task-watch";
export const MAX_ROLE_SKILLS = 5;
const watchRole: Record<Locale, string> = {
  en: "On-duty operations specialist",
  ru: "Дежурный операционный специалист",
  "pt-BR": "Especialista operacional de plantão",
};
const WATCH_ROLE_KEYS = new Set(Object.values(watchRole).map(normalizeRoleKey));
const isWatchRoleTitle = (key: string) => WATCH_ROLE_KEYS.has(key);
export const isWatch = (r: { skills: readonly string[] }) => r.skills.some((s) => fold(s) === WATCH);
const isActiveAgent = (m: Directory["members"][number]) => m.kind === "agent" && !m.excluded;
const staffed = (team: Directory) =>
  team.members.some(
    (m) =>
      isActiveAgent(m) &&
      (isWatch({ skills: m.skills ?? [] }) || !!m.customSkills?.some((c) => fold(c.id) === WATCH)),
  );
const same = (a: Brief["roles"][number], b: Brief["roles"][number]) =>
  normalizeRoleKey(a.role) === normalizeRoleKey(b.role) || (isWatch(a) && isWatch(b));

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
    if (!label || [...label].length > 48 || restricted(label) || isReservedSkillId(label)) return;
    const idKey = fold(id).replace(/\s+/g, "");
    if (
      idKey === WATCH ||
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
      if (restricted(custom.instruction)) continue;
      push(custom.id, custom.label, "project");
    }
  }
  return out;
}

// Local IDs and subscription choices are never controlled by model output.
export function proposal(
  plan: Plan,
  team: Directory,
  locale: Locale = "en",
  recommend = true,
  library?: readonly SkillBlockOption[],
): Brief {
  const tasks: WorkItem[] = [];
  const roles: Brief["roles"] = [];
  const subgoals: Subgoal[] = [];
  const subscriptionId = preferred(team);
  const knownSkills = new Map(
    collectSkillLibrary(team, library).map((entry) => [fold(entry.label), entry.label]),
  );
  const activeAccountIds = new Set(available(team).map((account) => account.id));
  const findActiveByRole = (roleKey: string) => {
    const candidates = team.members.filter(
      (m) => isActiveAgent(m) && normalizeRoleKey(m.role) === roleKey,
    );
    return (
      candidates.find((m) => !!m.subscriptionId && activeAccountIds.has(m.subscriptionId)) ??
      candidates[0]
    )?.id;
  };
  for (const branch of plan.branches) {
    const sub = { id: key(), title: branch.title, reason: branch.reason };
    subgoals.push(sub);
    for (const task of branch.tasks) {
      const classified = classifyRole(task.role);
      if (classified.kind === "invalid") throw new ProposalError("role");
      let id =
        classified.kind === "captain"
          ? "captain"
          : classified.kind === "officer"
            ? service
            : findActiveByRole(classified.key);
      if (!id && classified.kind === "specialist") {
        if (isWatchRoleTitle(classified.key)) throw new ProposalError("role");
        let entry = roles.find((r) => normalizeRoleKey(r.role) === classified.key);
        if (!entry) {
          entry = { id: key(), role: classified.label, skills: [], subscriptionId };
          roles.push(entry);
        }
        for (const rawSkill of task.skills) {
          if (entry.skills.length >= MAX_ROLE_SKILLS) break;
          const skill = knownSkills.get(fold(rawSkill)) ?? rawSkill;
          if (!entry.skills.some((s) => fold(s) === fold(skill))) entry.skills.push(skill);
        }
        id = entry.id;
      }
      if (!id) throw new ProposalError("role");
      tasks.push({
        id: key(),
        goalId: sub.id,
        title: task.title,
        detail: task.detail,
        ownerIds: [id],
        status: "pending",
      });
    }
  }
  // A recommendation only: a role without any task, selected by default and
  // freely deselectable. Added when neither the future nor current crew has it.
  if (recommend && !roles.some(isWatch) && !staffed(team))
    roles.push({ id: key(), role: watchRole[locale] ?? watchRole.en, skills: [WATCH], subscriptionId });
  return { title: plan.title, result: plan.result, roles, tasks, subgoals };
}

export type Launch = { taskId: string; agentId: string };
export type Choices = {
  tasks: Set<string>;
  staff: Set<string>;
  accounts: Map<string, string>;
  skills?: Map<string, string[]>;
  consent?: string;
  pending?: boolean;
  failed?: boolean;
};
// Declined tasks and roles stay declined after a revision. The recommended
// specialist is matched by skill, so a locale change cannot reset a refusal,
// and an earlier account or skill choice is kept rather than switched.
export function initialChoices(plan: Brief, previous?: Brief, choices?: Choices): Choices {
  const rel = previous && choices ? relate(plan, previous) : undefined;
  const accounts = new Map<string, string>();
  const skills = new Map<string, string[]>();
  for (const role of plan.roles) {
    const old = rel?.roles.get(role);
    const id = (old && choices?.accounts.get(old.id)) ?? role.subscriptionId;
    if (id) accounts.set(role.id, id);
    const editedSkills = old ? choices?.skills?.get(old.id) : undefined;
    if (editedSkills) skills.set(role.id, sanitizeEditedSkills(role, editedSkills));
  }
  return {
    accounts,
    ...(skills.size ? { skills } : {}),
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
  if (isWatch(role)) {
    seen.add(WATCH);
    out.push(WATCH);
  }
  const limit = isWatch(role) ? MAX_ROLE_SKILLS + 1 : MAX_ROLE_SKILLS;
  for (const raw of edited) {
    if (out.length >= limit) break;
    const label = raw.normalize("NFC").replace(/\s+/gu, " ").trim();
    if (!label || [...label].length > 48 || restricted(label) || isReservedSkillId(label)) continue;
    const key = fold(label);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(label);
  }
  return out;
}

export function selectedPlan(
  plan: Brief,
  inclusion: ReadonlySet<string>,
  agents: ReadonlySet<string>,
  accounts?: ReadonlyMap<string, string>,
  roleSkills?: ReadonlyMap<string, readonly string[]>,
  team?: Directory,
): Brief {
  // An edit explicitly replaces just the title and reason of one existing
  // branch. The host retains all of its assignments, statuses and outputs.
  if (!plan.tasks.length) return { ...plan, roles: [] };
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
    .map((task) => ({
      ...task,
      ownerIds: [
        ...new Set(
          task.ownerIds.map((id) =>
            (assignments.has(id) && !agents.has(id)) || isExcludedAgent(id) ? service : id,
          ),
        ),
      ],
      status: "pending" as const,
    }));
  const subgoals = plan.subgoals?.filter((sub) => tasks.some((t) => t.goalId === sub.id));
  // The taskless recommended specialist is hired only while its box is checked.
  const roles = plan.roles
    .filter(
      (r) =>
        tasks.some((t) => t.ownerIds.includes(r.id)) ||
        (isWatch(r) && !plan.tasks.some((t) => t.ownerIds.includes(r.id)) && agents.has(r.id)),
    )
    .map((role) => ({
      ...role,
      skills: sanitizeEditedSkills(role, roleSkills?.get(role.id)),
      subscriptionId: accounts?.get(role.id) ?? role.subscriptionId,
    }));
  return { ...plan, roles, tasks, subgoals };
}

// Bind consent to the exact task, actor, and account. Never skip a human
// action to run a later task.
export function firstRun(plan: Brief, team: Directory) {
  const task = plan.tasks[0];
  const id = task?.ownerIds[0];
  if (
    !task ||
    !id ||
    id === "captain" ||
    task.ownerIds.length !== 1 ||
    task.action ||
    task.output ||
    task.status !== "pending"
  )
    return;
  const existing = team.members.find((m) => m.id === id);
  if (existing && !isActiveAgent(existing)) return;
  const subscriptionId = existing
    ? existing.subscriptionId
    : plan.roles.find((role) => role.id === id)?.subscriptionId;
  const account = available(team).find((c) => c.id === subscriptionId);
  if (!account) return;
  return {
    launch: { taskId: task.id, agentId: id },
    accountId: account.id,
    consent: JSON.stringify([
      task.id,
      task.title,
      task.detail,
      id,
      account.id,
      account.profileId,
      account.machineId,
    ]),
  };
}
