import { useEffect, useRef, useState } from "react";
import { Check, ChevronDown, MessageSquare, X } from "lucide-react";
import { Button, Notice } from "#controls";
import type { Brief, Connection, Directory } from "@contract";
import { useCopy } from "#locale";
import { fold } from "./decode";
import { isReservedSkillId } from "./roles";
import {
  MAX_ROLE_SKILLS,
  available,
  collectSkillLibrary,
  firstRun,
  initialChoices,
  isWatch,
  preferred,
  selectedPlan,
  type Choices,
  type Launch,
  type SkillBlockOption,
} from "./plan";
import { mission } from "./missionCopy";
import s from "./review.module.css";

type Props = {
  plan: Brief;
  team: Directory;
  onAccept: (brief: Brief, run?: Launch) => Promise<void>;
  onBack: () => void;
  choices?: Choices;
  onChoices?: (value: Choices) => void;
  skills?: readonly SkillBlockOption[];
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
  const watch = isWatch(role);
  const idle = watch && !related.length;
  const visibleSkills = assignedSkills.filter(
    (skill) => !isWatch({ skills: [skill] }) && !isReservedSkillId(skill),
  );
  const hasTasks = idle || related.some((task) => includedTasks.has(task.id));
  const selected = checked && hasTasks;
  const taken = new Set(visibleSkills.map(fold));
  const addable = selected && !idle ? library.filter((item) => !taken.has(fold(item.label))) : [];

  return (
    <div className={hasTasks ? s.role : `${s.role} ${s.inactive}`}>
      <label>
        <input
          type="checkbox"
          checked={selected}
          disabled={pending || !hasTasks}
          onChange={() => onToggleRole(role.id)}
        />
        <span>
          {role.role}
          <span className={s.detail}>
            {!hasTasks
              ? words.inactiveRole
              : idle
                ? words.watchNote
                : watch
                  ? [words.watchNote, ...related.map((t) => t.title)].join(" · ")
                  : related.map((t) => t.title).join(" · ")}
          </span>
        </span>
      </label>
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
              <span>
                <select
                  aria-label={words.addSkill + " · " + role.role}
                  disabled={pending}
                  value=""
                  onChange={(e) => {
                    const picked = e.currentTarget.value;
                    if (picked) onChangeSkills(role.id, [...visibleSkills, picked]);
                  }}
                >
                  <option value="">{words.addSkill}…</option>
                  {addable.map((item) => (
                    <option key={item.id} value={item.label}>
                      {item.label}
                    </option>
                  ))}
                </select>
                <ChevronDown aria-hidden />
              </span>
            </label>
          )}
        </div>
      )}
      {selected &&
        (accounts.length > 1 || !activeAccountId ? (
          <label className={s.account}>
            {words.subscription}
            <span>
              <select
                aria-label={words.subscription + " · " + role.role}
                aria-invalid={!activeAccountId}
                disabled={pending || !accounts.length}
                value={activeAccountId}
                onChange={(e) => onAssignAccount(role.id, e.currentTarget.value)}
              >
                {!activeAccountId && (
                  <option disabled value="">
                    {words.choose}
                  </option>
                )}
                {accounts.map((account) => (
                  <option key={account.id} value={account.id}>
                    {accountName(account.id)}
                  </option>
                ))}
              </select>
              <ChevronDown aria-hidden />
            </span>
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
  disabled,
  canRun = true,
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
  const approved = selectedPlan(plan, tasks, staff, roleAccounts, state.skills, team);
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
  const first = canRun && !edit ? firstRun(approved, team) : undefined;
  const launch = first && first.consent === state.consent ? first.launch : undefined;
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
    write({ ...state, accounts: selected, failed: false, consent: undefined });
  }

  function changeSkills(roleId: string, nextList: string[]) {
    const nextMap = new Map(state.skills);
    nextMap.set(roleId, nextList);
    write({ ...state, skills: nextMap, failed: false, consent: undefined });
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
    write({ ...state, [key]: next, failed: false, consent: undefined });
  }

  async function accept() {
    if (blocked || accepting.current) return;
    accepting.current = true;
    write({ ...state, pending: true, failed: false });
    try {
      await onAccept(approved, launch);
    } catch {
      if (mounted.current) {
        write({ ...state, failed: true, pending: false, consent: undefined });
      }
    } finally {
      accepting.current = false;
    }
  }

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
              .map((task) => (
                <label key={task.id}>
                  <input
                    type="checkbox"
                    checked={tasks.has(task.id)}
                    disabled={pending}
                    onChange={() => toggle("tasks", task.id)}
                  />
                  <span>
                    {task.title}
                    <small>
                      {task.ownerIds
                        .map((uid) =>
                          person(
                            (roleIds.has(uid) && !staff.has(uid)) || isExcludedAgent(uid) ? "mira" : uid,
                          ),
                        )
                        .filter((name, i, list) => list.indexOf(name) === i)
                        .join(", ")}
                    </small>
                    <span className={s.detail}>{task.detail}</span>
                  </span>
                </label>
              ))}
          </section>
        ))}
      {first && (
        <label className={s.launch}>
          <input
            type="checkbox"
            checked={!!launch}
            disabled={blocked}
            onChange={(e) => write({ ...state, consent: e.target.checked ? first.consent : undefined })}
          />
          <span>
            {words.first}
            <small>
              {approved.tasks[0]!.title} · {person(first.launch.agentId)} · {accountName(first.accountId)}
            </small>
            <span className={s.detail}>{words.request}</span>
          </span>
        </label>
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
          {pending ? words.saving : edit ? words.saveEdit : words.approve + " · " + approved.tasks.length}
        </Button>
      </footer>
    </div>
  );
}
