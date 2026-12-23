import { useEffect, useRef, useState } from "react";
import { Check, MessageSquare, X } from "lucide-react";
import { Button, Notice, Select, Checkbox } from "#controls";
import type { Brief, Connection, Directory } from "@contract";
import { useCopy, useLocale } from "#locale";
import { dutyOf } from "../../../crew/ui/web";
import { fold } from "./decode";
import { parseDifficulty } from "./difficulty";
import { ReviewTask } from "./ReviewTask";
import { isReservedSkillId } from "./roles";
import {
  MAX_ROLE_SKILLS,
  available,
  collectSkillLibrary,
  firstTask,
  initialChoices,
  launches,
  preferred,
  selectedPlan,
  submitApproval,
  type AtOnce,
  type Choices,
  type Launch,
  type PlanBrief,
  type SkillBlockOption,
} from "./plan";
import { mission } from "./missionCopy";
import s from "./review.module.css";

// Approval has one receiver: a host that starts the first task only, or one that can start several at once.
type Receiver =
  | { onAccept: (brief: PlanBrief, run?: Launch) => Promise<void>; atOnce?: never }
  | { atOnce: AtOnce; onAccept?: never };

type Props = Receiver & {
  plan: PlanBrief;
  team: Directory;
  onBack: () => void;
  choices?: Choices;
  onChoices?: (value: Choices) => void;
  skills?: readonly SkillBlockOption[];
  /** The captain already said yes in words: the card approves itself, as if pressed. */
  go?: boolean;
  onGo?: () => void;
  disabled?: boolean;
  canRun?: boolean;
};

type RoleCardProps = {
  role: Brief["roles"][number];
  related: Brief["tasks"];
  includedTasks: ReadonlySet<string>;
  checked: boolean;
  pending?: boolean;
  activeAccountId: string;
  accounts: readonly Connection[];
  accountName: (id: string) => string;
  assignedSkills: readonly string[];
  library: readonly SkillBlockOption[];
  words: (typeof mission)["en"];
  onToggleRole: (id: string) => void;
  onAssignAccount: (roleId: string, accountId: string) => void;
  onChangeSkills: (roleId: string, next: string[]) => void;
};

function RoleCard({
  role,
  related,
  includedTasks,
  checked,
  pending,
  activeAccountId,
  accounts,
  accountName,
  assignedSkills,
  library,
  words,
  onToggleRole,
  onAssignAccount,
  onChangeSkills,
}: RoleCardProps) {
  const { language } = useLocale();
  const duty = dutyOf(role.skills);
  const idle = !!duty && !related.length;
  const visibleSkills = assignedSkills.filter(
    (skill) => !dutyOf([skill]) && !isReservedSkillId(skill),
  );
  const hasTasks = idle || related.some((task) => includedTasks.has(task.id));
  const selected = checked && hasTasks;
  const taken = new Set(visibleSkills.map(fold));
  const addable = selected && !idle ? library.filter((item) => !taken.has(fold(item.label))) : [];

  return (
    <div className={hasTasks ? s.role : `${s.role} ${s.inactive}`}>
      <Checkbox checked={selected} disabled={pending || !hasTasks} onChange={() => onToggleRole(role.id)}>
        <span>
          {role.role}
          <span className={s.detail}>
            {!hasTasks
              ? words.inactiveRole
              : duty
                ? [duty.note[language], ...related.map((t) => t.title)].join(" · ")
                : related.map((t) => t.title).join(" · ")}
          </span>
        </span>
      </Checkbox>
      {(visibleSkills.length > 0 || addable.length > 0) && (
        <div className={s.skillsBlock}>
          {visibleSkills.length > 0 && (
            <div className={s.skillList} aria-label={words.skills + " · " + role.role}>
              {visibleSkills.map((skill) => (
                <span className={s.skillChip} key={skill}>
                  <span>{skill}</span>
                  {selected && (
                    <button
                      type="button"
                      className={s.skillRemove}
                      disabled={pending}
                      aria-label={words.removeSkill + ": " + skill}
                      onClick={() =>
                        onChangeSkills(
                          role.id,
                          visibleSkills.filter((item) => fold(item) !== fold(skill)),
                        )
                      }
                    >
                      <X aria-hidden />
                    </button>
                  )}
                </span>
              ))}
            </div>
          )}
          {addable.length > 0 && visibleSkills.length < MAX_ROLE_SKILLS && (
            <label className={s.skillAdd}>
              <Select
                aria-label={words.addSkill + " · " + role.role}
                disabled={pending}
                value=""
                onChange={(picked) => {
                  if (picked) onChangeSkills(role.id, [...visibleSkills, picked]);
                }}
                options={[{ value: "", label: words.addSkill + "…" }, ...addable.map((item) => ({ value: item.label, label: item.label }))]}
              />
            </label>
          )}
        </div>
      )}
      {selected &&
        (accounts.length > 1 || !activeAccountId ? (
          <label className={s.account}>
            {words.subscription}
            <Select
              aria-label={words.subscription + " · " + role.role}
              aria-invalid={!activeAccountId}
              disabled={pending || !accounts.length}
              value={activeAccountId}
              onChange={(account) => onAssignAccount(role.id, account)}
              options={[
                ...(activeAccountId ? [] : [{ value: "", label: words.choose, disabled: true }]),
                ...accounts.map((account) => ({ value: account.id, label: accountName(account.id) })),
              ]}
            />
          </label>
        ) : (
          <span className={s.only}>{accountName(activeAccountId)}</span>
        ))}
    </div>
  );
}

export function Review({
  plan,
  team,
  onAccept,
  onBack,
  choices,
  onChoices,
  skills,
  go,
  onGo,
  disabled,
  canRun = true,
  atOnce,
}: Props) {
  const words = useCopy(mission);
  const [local, setLocal] = useState(() => initialChoices(plan));
  const state = choices ?? local;
  const write = onChoices ?? setLocal;
  const accepting = useRef(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      accepting.current = false;
    };
  }, []);
  const { tasks, staff, pending } = state;
  const accounts = available(team);
  const library = collectSkillLibrary(team, skills);
  const roleAccounts = new Map(state.accounts);
  const fallback = preferred(team);
  for (const role of plan.roles) {
    const assigned = role.subscriptionId ?? fallback;
    if (assigned && !roleAccounts.has(role.id)) roleAccounts.set(role.id, assigned);
  }
  const approved = selectedPlan(
    plan,
    tasks,
    staff,
    roleAccounts,
    state.skills,
    team,
    state.difficulties,
  );
  const roleIds = new Set(plan.roles.map((r) => r.id));
  const isExcludedAgent = (uid: string) =>
    uid !== "captain" &&
    uid !== "mira" &&
    !roleIds.has(uid) &&
    team.members.some((m) => m.id === uid && m.kind === "agent" && m.excluded);
  const hasExcludedFallback = plan.tasks.some(
    (t) => tasks.has(t.id) && t.ownerIds.some(isExcludedAgent),
  );
  const hasFallback =
    plan.roles.some(
      (r) => !staff.has(r.id) && plan.tasks.some((t) => tasks.has(t.id) && t.ownerIds.includes(r.id)),
    ) || hasExcludedFallback;
  const missing = approved.roles.some(
    (role) => !accounts.some((account) => account.id === role.subscriptionId),
  );
  const edit = !plan.tasks.length && plan.subgoals?.length === 1;
  const several = atOnce && !edit ? launches(approved, team, atOnce.busyAgentIds, canRun) : undefined;
  const start = edit || atOnce ? undefined : firstTask(approved, team);
  const first = canRun && start && "launch" in start ? start : undefined;
  // Approving is the one consent: the tasks named in the note are exactly the ones handed over.
  const starting = several?.runs ?? (first ? [first] : []);
  // The task's own reason comes first; "busy" is told only of a task that could start.
  const hold = several?.hold ?? (start && "hold" in start ? start.hold : start && !canRun ? "busy" : undefined);
  const firstOnly = starting.length === 1 && starting[0]!.launch.taskId === approved.tasks[0]?.id;
  const blocked = disabled || pending || missing || (!edit && !approved.tasks.length);

  const accountName = (id: string) => {
    const account = accounts.find((a) => a.id === id);
    if (!account) return words.choose;
    const machine = team.machines.find((m) => m.id === account.machineId);
    return [...new Set([account.name, account.provider, machine?.name].filter(Boolean))].join(" · ");
  };

  function assign(roleId: string, id: string) {
    if (!accounts.some((a) => a.id === id)) return;
    const selected = new Map(state.accounts);
    selected.set(roleId, id);
    write({ ...state, accounts: selected, failed: false });
  }

  function changeSkills(roleId: string, nextList: string[]) {
    const nextMap = new Map(state.skills);
    nextMap.set(roleId, nextList);
    write({ ...state, skills: nextMap, failed: false });
  }

  function changeDifficulty(taskId: string, raw: string) {
    const nextMap = new Map(state.difficulties);
    if (!raw) {
      nextMap.delete(taskId);
    } else {
      const parsed = parseDifficulty(raw);
      if (parsed === undefined) return;
      nextMap.set(taskId, parsed);
    }
    write({ ...state, difficulties: nextMap, failed: false });
  }

  // The first officer is shown by the real directory name; the dictionary
  // label is only a fallback when the member is missing.
  const officerName = () => team.members.find((m) => m.id === "mira")?.name.trim() || words.mira;
  const person = (id: string) => {
    if (id === "mira") return officerName();
    const member = team.members.find((m) => m.id === id);
    if (member) return [member.name, member.role].filter(Boolean).join(" · ");
    return plan.roles.find((r) => r.id === id)?.role ?? (id === "captain" ? words.captain : officerName());
  };

  function toggle(key: "tasks" | "staff", id: string) {
    const next = new Set(state[key]);
    if (!next.delete(id)) next.add(id);
    write({ ...state, [key]: next, failed: false });
  }

  async function accept() {
    if (blocked || accepting.current) return;
    write({ ...state, pending: true, failed: false });
    try {
      await submitApproval(
        accepting,
        approved,
        atOnce ? { atOnce, runs: starting.map((ready) => ready.launch) } : { onAccept, run: first?.launch },
      );
    } catch {
      if (mounted.current) {
        write({ ...state, failed: true, pending: false });
      }
    }
  }

  useEffect(() => {
    if (!go || blocked) return;
    onGo?.();
    void accept();
  }, [go, blocked]);

  return (
    <div className={s.review} aria-busy={!!pending}>
      <div>
        {edit && <small>{words.editTitle}</small>}
        <h2>{plan.title}</h2>
        <p>{plan.result}</p>
        {edit && <small>{words.keep}</small>}
      </div>
      {!!plan.roles.length && !edit && (
        <div>
          <h3>{words.team}</h3>
          <div className={s.team}>
            {plan.roles.map((role) => {
              const id = roleAccounts.get(role.id);
              const active = id && accounts.some((a) => a.id === id) ? id : "";
              return (
                <RoleCard
                  key={role.id}
                  role={role}
                  related={plan.tasks.filter((task) => task.ownerIds.includes(role.id))}
                  includedTasks={tasks}
                  checked={staff.has(role.id)}
                  pending={pending}
                  activeAccountId={active}
                  accounts={accounts}
                  accountName={accountName}
                  assignedSkills={state.skills?.get(role.id) ?? role.skills}
                  library={library}
                  words={words}
                  onToggleRole={(roleId) => toggle("staff", roleId)}
                  onAssignAccount={assign}
                  onChangeSkills={changeSkills}
                />
              );
            })}
          </div>
          <small>{hasFallback ? words.fallback : words.settings}</small>
        </div>
      )}
      {!plan.roles.length && !edit && hasExcludedFallback && <small>{words.fallback}</small>}
      {!edit &&
        plan.subgoals?.map((g, index) => (
          <section key={g.id}>
            <h3>
              <span>{String(index + 1).padStart(2, "0")}</span>
              {g.title}
            </h3>
            <p>{g.reason}</p>
            {plan.tasks
              .filter((t) => t.goalId === g.id)
              .map((task) => {
                const ownersLabel = task.ownerIds
                  .map((uid) =>
                    person(
                      (roleIds.has(uid) && !staff.has(uid)) || isExcludedAgent(uid) ? "mira" : uid,
                    ),
                  )
                  .filter((name, i, list) => list.indexOf(name) === i)
                  .join(", ");
                return (
                  <ReviewTask
                    key={task.id}
                    task={task}
                    checked={tasks.has(task.id)}
                    disabled={pending}
                    ownersLabel={ownersLabel}
                    difficulty={state.difficulties?.get(task.id) ?? task.difficulty}
                    words={words}
                    onToggle={() => toggle("tasks", task.id)}
                    onChangeDifficulty={(raw) => changeDifficulty(task.id, raw)}
                  />
                );
              })}
          </section>
        ))}
      {!edit && !!approved.departments?.length && (
        <section aria-label={words.department}>
          {approved.departments.map((department) => (
            <p key={department.name}>
              <b>{words.department}:</b> {department.name}
              {department.leadId ? " · " + person(department.leadId) : ""}
              {" · "}
              {department.taskIds
                .map((id) => approved.tasks.find((task) => task.id === id)?.title)
                .filter(Boolean)
                .join(", ")}
            </p>
          ))}
        </section>
      )}
      {starting.length > 0 && (
        <div className={s.launch} role="note">
          {firstOnly ? words.first : words.together}
          {starting.map(({ launch, accountId }) => (
            <small key={launch.taskId}>
              {approved.tasks.find((task) => task.id === launch.taskId)?.title} · {person(launch.agentId)} ·{" "}
              {accountName(accountId)}
            </small>
          ))}
          <span className={s.detail}>{starting.length > 1 ? words.requestMany : words.request}</span>
        </div>
      )}
      {hold && (
        <div className={s.launch} role="note">
          {words.hold[hold]}
          <span className={s.detail}>{words.board}</span>
        </div>
      )}
      {missing && <Notice error>{words.missing}</Notice>}
      {state.failed && <Notice error>{words.failed}</Notice>}
      <footer>
        <Button onClick={onBack} disabled={pending}>
          <MessageSquare />
          {words.revise}
        </Button>
        <Button onClick={accept} variant="primary" disabled={blocked}>
          <Check />
          {pending
            ? words.saving
            : edit
              ? words.saveEdit
              : (starting.length ? words.approveStart : words.approve) + " · " + approved.tasks.length}
        </Button>
      </footer>
    </div>
  );
}
