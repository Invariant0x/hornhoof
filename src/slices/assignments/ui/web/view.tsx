import { useEffect, useId, useState, useRef, type FormEvent } from "react";
import {
  AlertTriangle,
  Bot,
  ArrowUpRight,
  CheckCircle2,
  ChevronRight,
  ChevronsUp,
  SearchX,
  CirclePause,
  Columns3,
  Network,
  List,
  MessageSquare,
  Pencil,
  Plus,
  Search,
  SlidersHorizontal,
  Target,
  UserRoundPen,
  Users,
  X,
} from "lucide-react";
import type { AssignmentsProps, Directory, Member, WorkItem, Subgoal } from "@contract";
import {
  allowedStatuses,
  availableAgents,
  clean,
  columns,
  handedOff,
  directoryIndex,
  localToday,
  nameOf,
  progressOf,
  replaceItem,
  statuses,
  TaskError,
  unassigned,
  visibleRows,
  watchLocalDay,
  workloads,
  type Workload,
  type Filters,
  type Index,
  type Row,
  type Status,
} from "./model";
import { Button, CutFrame } from "#controls";
import Goals from "./Goals";
import { Avatar, Due, Who, State, Select } from "./TaskParts";
import TaskRun, { type Execution } from "./TaskRun";
import { useCopy, useLocale } from "#locale";
import { copy } from "./copy";
import orbit from "./assets/orbit.svg?inline";
import s from "./tracker.module.css";

const empty: Directory = { members: [], subscriptions: [], machines: [] };
const modes = [
  ["board", Columns3],
  ["list", List],
  ["people", Users],
  ["goals", Network],
] as const;
type Mode = (typeof modes)[number][0];
type Jump = (item: WorkItem) => void;
function useLocalToday() {
  const [today, setToday] = useState(() => localToday());
  useEffect(() => {
    setToday(localToday());
    return watchLocalDay(setToday);
  }, []);
  return today;
}
function TaskTitle({ row, today, index }: { row: Row; today: string; index?: Index }) {
  const t = useCopy(copy);
  const from = row.item.handoff && row.item.status === "handed-off" ? row.item.handoff.from : undefined;
  const { item, no } = row;
  return (
    <span className={s.titles}>
      <span className={s.title}>{item.title}</span>
      {item.status === "blocked" && item.reason ? (
        <span className={s.issue}>
          <AlertTriangle />
          {item.reason}
        </span>
      ) : (
        item.detail && <span className={s.note}>{item.detail}</span>
      )}
      {from && (
        <span className={s.note} data-handoff>
          {t.handedFrom} {index?.people.get(from)?.name ?? from}
        </span>
      )}
      <span className={s.serial}>
        {no}
        <Due item={item} today={today} />
        {item.output && item.status !== "done" && (
          <span className={s.review}>
            <Bot />
            {t.result}
          </span>
        )}
        {item.priority === "high" && (
          <span title={t.highPriority}>
            <ChevronsUp />
            {t.important}
          </span>
        )}
      </span>
    </span>
  );
}
type RowsProps = { rows: Row[]; open: Jump; assign?: Jump; index: Index; today: string };
function Action({ item, jump, paused }: { item: WorkItem; jump?: Jump; paused?: boolean }) {
  if (!item.action || !jump) return null;
  return (
    <Button variant="secondary" disabled={paused} className={s.action} onClick={() => jump(item)}>
      {item.action.label}
      <ArrowUpRight />
    </Button>
  );
}
function Board({
  rows,
  assign,
  index,
  open,
  paused,
  jump,
  status,
  today,
  onSelectStatus,
}: {
  paused?: boolean;
  jump?: Jump;
  status: Filters["status"];
  onSelectStatus: (status: Status) => void;
} & RowsProps) {
  const t = useCopy(copy);
  const handed = rows.some((r) => r.item.status === handedOff);
  const shown = status ? [status] : handed ? [...columns, handedOff] : columns;
  const cancelledCount = status ? 0 : rows.filter((r) => r.item.status === "cancelled").length;
  return (
    <>
      <div className={s.board} data-single={!!status} data-wide={handed && !status}>
        {shown.map((state) => {
          const group = rows.filter((r) => r.item.status === state);
          return (
            <section key={state} className={s.column} data-status={state} data-empty={!group.length}>
              <h3>
                <State status={state} count={group.length} />
              </h3>
              {group.map((row) => (
                <CutFrame as="article" key={row.item.id} className={s.card}>
                  <button
                    type="button"
                    className={s.cardBody}
                    onClick={() => open(row.item)}
                    aria-label={row.item.title}
                  >
                    <TaskTitle row={row} today={today} index={index} />
                    <ChevronRight className={s.chevron} />
                  </button>
                  <Who row={row} assign={assign} />
                  <Action item={row.item} jump={jump} paused={paused} />
                </CutFrame>
              ))}
              {!group.length && <p className={s.quiet}>{t.noTasks}</p>}
            </section>
          );
        })}
      </div>
      {cancelledCount > 0 && (
        <div className={s.cancelledBar}>
          <Button
            type="button"
            variant="ghost"
            className={s.cancelledToggle}
            onClick={() => onSelectStatus("cancelled")}
          >
            <State status="cancelled" count={cancelledCount} />
            <ChevronRight aria-hidden />
          </Button>
        </div>
      )}
    </>
  );
}
function Table({ rows, index, open, assign, today }: RowsProps) {
  const t = useCopy(copy);
  return (
    <div className={s.table}>
      <div className={s.head}>
        <span>{t.task}</span>
        <span>{t.assignees}</span>
        <span>{t.subscription}</span>
        <span>{t.status}</span>
      </div>
      {rows.map((row) => {
        const names = [
          ...new Set(row.owners.map((m) => index.connection(m)?.name).filter(Boolean)),
        ].join(", ");
        return (
          <div className={s.line} key={row.item.id} data-status={row.item.status}>
            <button
              className={s.openTask}
              type="button"
              onClick={() => open(row.item)}
              aria-label={row.item.title}
            >
              <TaskTitle row={row} today={today} index={index} />
            </button>
            <Who row={row} assign={assign} />
            <span className={s.link} title={names}>
              {names || "—"}
            </span>
            <State status={row.item.status} />
          </div>
        );
      })}
    </div>
  );
}
function Person({ person, index }: { person?: Member; index: Index }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const sub = index.connection(person);
  const machine = index.devices.get(person?.machineId ?? sub?.machineId ?? "");
  const busy = index.current.get(person?.id ?? "")?.length ?? 0;
  return (
    <div className={s.person}>
      <Avatar person={person} />
      <div>
        <strong>{nameOf(person, language)}</strong>
        {person && (
          <p>
            {[person.role, person.kind === "agent" ? t.agent : t.person].filter(Boolean).join(" · ")}
          </p>
        )}
        {(sub || machine) && (
          <p className={(!sub?.enabled && sub) || machine?.online === false ? s.off : s.muted}>
            {[
              sub?.name,
              sub && !sub.enabled ? t.disabled : "",
              machine?.name,
              machine?.online === false ? t.offline : "",
            ]
              .filter(Boolean)
              .join(" · ")}
          </p>
        )}
      </div>
      {person && (
        <span className={s.busy} data-active={busy > 0}>
          {busy ? t.states.active + " · " + busy : t.idle}
        </span>
      )}
    </div>
  );
}
type Actions = { open: Jump; assign?: Jump };
function WorkCell({ rows, label, open, assign }: { rows: Row[]; label: string } & Actions) {
  const t = useCopy(copy);
  function task({ item }: Row) {
    return (
      <div className={s.work} key={item.id}>
        <button
          type="button"
          className={s.workTitle}
          onClick={() => open(item)}
          title={item.reason || item.title}
        >
          <span>{item.title}</span>
          {item.status === "blocked" && <AlertTriangle aria-label={t.states.blocked} />}
        </button>
        {assign && (
          <button
            type="button"
            className={s.reassign}
            title={t.changeAssignees}
            aria-label={t.assignees + " · " + item.title}
            onClick={() => assign(item)}
          >
            <UserRoundPen />
          </button>
        )}
      </div>
    );
  }
  return (
    <div className={s.workCell} data-empty={!rows.length}>
      <small>{label}</small>
      {rows.length ? task(rows[0]!) : <span className={s.muted}>—</span>}
      {rows.length > 1 && (
        <details>
          <summary>
            {t.more} {rows.length - 1}
          </summary>
          {rows.slice(1).map(task)}
        </details>
      )}
    </div>
  );
}
function People({
  groups,
  onTalk,
  ...actions
}: { groups: Workload[] } & Actions & Pick<AssignmentsProps, "onTalk">) {
  const t = useCopy(copy);
  const { language } = useLocale();
  return (
    <div className={s.people}>
      <div className={s.staffHead}>
        <span>{t.assignee}</span>
        <span>{t.now}</span>
        <span>{t.next}</span>
        <span>{t.status}</span>
      </div>
      {groups.map(({ id, person, now, next }) => {
        const status = now[0]?.item.status ?? next[0]?.item.status;
        return (
          <article className={s.staffLine} key={id}>
            <div className={s.identity}>
              {person?.kind === "agent" && onTalk ? (
                <CutFrame
                  as="button"
                  type="button"
                  className={s.talk}
                  aria-label={t.chat + " · " + person.name}
                  title={t.chat + " · " + person.name}
                  onClick={() => onTalk(person.id)}
                >
                  <MessageSquare />
                </CutFrame>
              ) : (
                <Avatar person={person} />
              )}
              <div>
                <strong>{nameOf(person, language)}</strong>
                {person && (
                  <small>
                    {[person.kind === "human" ? t.person : t.agent, person.role]
                      .filter(Boolean)
                      .join(" · ")}
                  </small>
                )}
              </div>
            </div>
            <WorkCell rows={now} label={t.now} {...actions} />
            <WorkCell rows={next} label={t.next} {...actions} />
            <div className={s.workStatus}>
              {status ? <State status={status} /> : <small>{t.noTasks}</small>}
            </div>
          </article>
        );
      })}
    </div>
  );
}

type PanelProps = Execution & {
  subgoals: readonly Subgoal[];
  item: WorkItem;
  today: string;
  draft: boolean;
  assignOnly: boolean;
  index: Index;
  canWrite: boolean;
  guided: boolean;
  close: () => void;
  save: (draft: WorkItem) => void;
  jump?: Jump;
};
function Panel({
  item,
  today,
  subgoals,
  index,
  canWrite,
  guided,
  paused,
  close,
  save,
  jump,
  draft,
  assignOnly,
  run,
  runningTask,
  failure,
  onMeeting,
  onSendToPhone,
}: PanelProps) {
  const t = useCopy(copy);
  const dueId = useId();
  const [editing, edit] = useState(draft || assignOnly);
  const [form, set] = useState(item);
  const [error, fail] = useState<TaskError["key"] | "failed" | "missingGoal" | null>(null);
  const ref = useRef<HTMLElement>(null);
  const locked = guided || Boolean(item.action) || assignOnly;
  const statusOptions = allowedStatuses(draft ? undefined : item, runningTask === item.id);
  const canAccept =
    !!item.output &&
    !locked &&
    !draft &&
    canWrite &&
    (item.status === "active" || item.status === "pending");
  const people = [...index.people.values()];
  const goalTitle = subgoals.find((g) => g.id === item.goalId)?.title;
  const patch = (next: Partial<WorkItem>) => {
    set((prev) => ({ ...prev, ...next }));
    fail(null);
  };
  function submit(e: FormEvent) {
    e.preventDefault();
    if (!canWrite) return;
    if (form.goalId && !subgoals.some((g) => g.id === form.goalId)) return fail("missingGoal");
    try {
      save(form);
      edit(false);
    } catch (e) {
      fail(e instanceof TaskError ? e.key : "failed");
    }
  }
  useEffect(() => {
    const previous = document.activeElement;
    ref.current?.querySelector<HTMLElement>(draft ? "input" : "button")?.focus({ preventScroll: true });
    return () => {
      if (previous instanceof HTMLElement) previous.focus({ preventScroll: true });
    };
  }, [draft]);
  return (
    <div
      className={s.scrim}
      data-quick={assignOnly}
      onClick={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      <aside
        className={s.panel}
        role="dialog"
        aria-label={assignOnly ? t.assign : draft ? t.newTask : t.details}
        aria-modal="true"
        ref={ref}
      >
        <header>
          {assignOnly ? <h3>{t.who}</h3> : <State status={item.status} />}
          <button type="button" className={s.icon} aria-label={t.close} onClick={close}>
            <X />
          </button>
        </header>
        {editing ? (
          <form onSubmit={submit} className={s.form} noValidate>
            <div className={s.scroll}>
              <h2>{draft ? t.newTask : locked ? item.title : t.editTask}</h2>
              {!locked && (
                <>
                  <label>
                    {t.title}
                    <input
                      required
                      maxLength={300}
                      value={form.title}
                      onChange={(e) => patch({ title: e.target.value })}
                    />
                  </label>
                  <label>
                    {t.description}
                    <textarea
                      maxLength={8000}
                      rows={3}
                      value={form.detail}
                      onChange={(e) => patch({ detail: e.target.value })}
                    />
                  </label>
                  {(subgoals.length > 0 || form.goalId) && (
                    <label>
                      {t.subgoal}
                      <Select
                        label={t.subgoal}
                        value={form.goalId ?? ""}
                        onChange={(id) => patch({ goalId: id || undefined })}
                      >
                        <option value="">{t.noSubgoal}</option>
                        {subgoals.map((g) => (
                          <option key={g.id} value={g.id}>
                            {g.title}
                          </option>
                        ))}
                      </Select>
                    </label>
                  )}
                  <div className={s.pair}>
                    <label>
                      {t.status}
                      <Select
                        label={t.taskStatus}
                        value={form.status}
                        onChange={(status) => patch({ status: status as Status })}
                      >
                        {!statusOptions.includes(form.status) && (
                          <option value={form.status} disabled>
                            {t.states[form.status]}
                          </option>
                        )}
                        {statusOptions.map((code) => (
                          <option key={code} value={code}>
                            {t.states[code]}
                          </option>
                        ))}
                      </Select>
                    </label>
                    <label>
                      {t.priority}
                      <Select
                        label={t.priority}
                        value={form.priority ?? "normal"}
                        onChange={(v) => patch({ priority: v as WorkItem["priority"] })}
                      >
                        <option value="normal">{t.normal}</option>
                        <option value="high">{t.high}</option>
                      </Select>
                    </label>
                  </div>
                  <div className={s.dueRow}>
                    <label htmlFor={dueId}>{t.dueDate}</label>
                    <div className={s.dueInput}>
                      <input
                        id={dueId}
                        type="date"
                        min="0001-01-01"
                        max="9999-12-31"
                        disabled={!canWrite}
                        value={form.dueOn ?? ""}
                        onChange={(e) => patch({ dueOn: e.target.value || undefined })}
                      />
                      {form.dueOn && (
                        <Button
                          type="button"
                          variant="ghost"
                          className={s.clearDue}
                          disabled={!canWrite}
                          aria-label={t.clearDue}
                          title={t.clearDue}
                          onClick={() => patch({ dueOn: undefined })}
                        >
                          <X aria-hidden />
                        </Button>
                      )}
                    </div>
                  </div>
                  {form.status === "blocked" && (
                    <label>
                      {t.reason}
                      <input
                        required
                        maxLength={2000}
                        value={form.reason ?? ""}
                        onChange={(e) => patch({ reason: e.target.value })}
                      />
                    </label>
                  )}
                </>
              )}
              {(people.length > 0 || !draft) && (
                <fieldset disabled={!canWrite} className={s.selection}>
                  <legend>
                    {t.assignees} · {form.ownerIds.length}
                  </legend>
                  {people.map((m) => (
                    <label className={s.choice} key={m.id}>
                      <input
                        type="checkbox"
                        checked={form.ownerIds.includes(m.id)}
                        onChange={(e) =>
                          patch({
                            ownerIds: e.target.checked
                              ? [...form.ownerIds, m.id]
                              : form.ownerIds.filter((id) => id !== m.id),
                          })
                        }
                      />
                      <Avatar person={m} />
                      <span>
                        <strong>{m.name}</strong>
                        <small>
                          {[m.kind === "human" ? t.person : t.agent, m.role].filter(Boolean).join(" · ")}
                        </small>
                      </span>
                    </label>
                  ))}
                  {!people.length && !draft && <p className={s.quiet}>{t.noTeam}</p>}
                </fieldset>
              )}
              {run && !locked && availableAgents(form, index).length > 0 && (
                <p className={s.runNote}>{t.saveFirst}</p>
              )}
            </div>
            {error && (
              <p role="alert" className={s.issue}>
                {t[error]}
              </p>
            )}
            <footer>
              <Button type="button" onClick={() => (draft || assignOnly ? close() : edit(false))}>
                {t.cancel}
              </Button>
              <Button type="submit" variant="primary" disabled={!canWrite}>
                {draft ? t.create : t.save}
              </Button>
            </footer>
          </form>
        ) : (
          <>
            <div className={s.scroll}>
              {goalTitle && (
                <p className={s.parentGoal}>
                  <Target />
                  {goalTitle}
                </p>
              )}
              <h2>{item.title}</h2>
              {item.priority === "high" && (
                <p className={s.attention}>
                  <ChevronsUp />
                  {t.highPriority}
                </p>
              )}
              <Due item={item} today={today} detailed />
              {item.detail && <p className={s.body}>{item.detail}</p>}
              {item.reason && (
                <div className={s.cause}>
                  <b>
                    <AlertTriangle />
                    {t.reason}
                  </b>
                  {item.reason}
                </div>
              )}
              <h4>{t.assignees}</h4>
              <Person person={index.people.get(item.ownerIds[0] ?? "")} index={index} />
              {item.ownerIds.slice(1).map((id) => (
                <Person key={id} person={index.people.get(id)} index={index} />
              ))}
              <TaskRun
                item={item}
                index={index}
                run={locked || draft ? undefined : run}
                onMeeting={draft ? undefined : onMeeting}
                onSendToPhone={draft ? undefined : onSendToPhone}
                paused={paused}
                runningTask={runningTask}
                failure={failure}
              />
            </div>
            {error && (
              <p role="alert" className={s.issue}>
                {t[error]}
              </p>
            )}
            {(canWrite || (item.action && jump)) && (
              <footer>
                {canWrite && (
                  <Button
                    type="button"
                    onClick={() => {
                      set(item);
                      fail(null);
                      edit(true);
                    }}
                  >
                    <Pencil />
                    {locked ? t.assign : t.edit}
                  </Button>
                )}
                {canAccept && (
                  <Button
                    variant="primary"
                    disabled={!!runningTask}
                    onClick={() => {
                      try {
                        save({ ...item, status: "done" });
                      } catch {
                        fail("failed");
                      }
                    }}
                  >
                    <CheckCircle2 />
                    {t.accept}
                  </Button>
                )}
                <Action item={item} jump={jump} paused={paused} />
              </footer>
            )}
          </>
        )}
      </aside>
    </div>
  );
}

export default function View({
  directory = empty,
  items = [],
  goal,
  subgoals = [],
  onGoal,
  guided = false,
  paused,
  onChange,
  onAction,
  onTalk,
  onRun,
  onMeeting,
  onSendToPhone,
  runningTask,
}: AssignmentsProps) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const today = useLocalToday();
  const [mode, show] = useState<Mode>("board");
  const [filters, filter] = useState<Filters>(clean);
  const [picking, pick] = useState(false);
  const [pending, setPending] = useState<string>();
  const [failure, setFailure] = useState<{ taskId: string; message: string }>();
  const requesting = useRef(false);
  const running = runningTask || pending;
  const [selected, select] = useState<{ id: string; draft?: WorkItem; assignOnly?: boolean } | null>(
    null,
  );
  const chosen = selected?.draft ?? items.find((t) => t.id === selected?.id);
  const index = directoryIndex(directory, items);
  const rows = visibleRows(items, index, mode === "goals" ? clean : filters, language);
  const { done, total } = progressOf(items);
  const active = Boolean(filters.owner || filters.status || filters.subscription);
  const narrowed = active || Boolean(filters.query.trim());
  const canWrite = !!onChange && !paused;
  const clear = () => {
    filter(clean);
    pick(false);
  };
  const open = (item: WorkItem) => {
    pick(false);
    select({ id: item.id });
  };
  const jump = onAction
    ? (item: WorkItem) => {
        if (paused || !item.action) return;
        select(null);
        onAction(item.action.id, item);
      }
    : undefined;
  const meet = onMeeting
    ? (item: WorkItem) => {
        if (paused || selected?.draft || !items.some((t) => t.id === item.id)) return;
        onMeeting(item);
      }
    : undefined;
  const sendToPhone = onSendToPhone
    ? (item: WorkItem) => {
        if (selected?.draft || !item.output?.text.trim() || !items.some((t) => t.id === item.id)) return;
        onSendToPhone(item);
      }
    : undefined;
  // The host owns the provider and document transaction. Never retry a paid
  // request on a render, a status change or an acknowledgement failure.
  async function request(agentId: string) {
    if (
      !chosen ||
      selected?.draft ||
      !onRun ||
      paused ||
      guided ||
      running ||
      requesting.current ||
      !availableAgents(chosen, index).some((a) => a.id === agentId)
    )
      return;
    const taskId = chosen.id;
    requesting.current = true;
    setPending(taskId);
    setFailure(undefined);
    try {
      await onRun(taskId, agentId);
    } catch (e) {
      const message = e instanceof Error ? e.message : typeof e === "string" ? e : "";
      setFailure({ taskId, message: message.trim() || t.runFailed });
    } finally {
      requesting.current = false;
      setPending(undefined);
    }
  }
  const save = (draft: WorkItem) => {
    if (!canWrite || !selected || draft.id === running) return;
    onChange(replaceItem(items, draft, guided || !!selected.assignOnly, running));
    if (selected.draft) clear();
    const showDetails =
      onRun && !guided && !selected.assignOnly && availableAgents(draft, index).length > 0;
    select(showDetails ? { id: draft.id } : null);
  };
  function add(goalId?: string) {
    if (guided || !canWrite) return;
    const id =
      crypto.randomUUID?.() ??
      Array.from(crypto.getRandomValues(new Uint32Array(4)), (n) =>
        n.toString(16).padStart(8, "0"),
      ).join("");
    pick(false);
    select({
      id,
      draft: {
        id,
        goalId,
        title: "",
        detail: "",
        ownerIds:
          mode !== "goals" && filters.owner && filters.owner !== unassigned ? [filters.owner] : [],
        status: "pending",
      },
    });
  }
  useEffect(() => {
    select(null);
    clear();
  }, [goal]);
  const assign =
    canWrite && directory.members.length
      ? (item: WorkItem) => {
          pick(false);
          select({ id: item.id, assignOnly: true });
        }
      : undefined;
  const list = { rows, open, index, assign, today };
  const groups = mode === "people" ? workloads(rows, index, filters) : [];
  const emptyList = mode === "people" ? !groups.length : !rows.length;
  const createTask = !guided && onChange && (
    <Button
      variant="primary"
      className={s.newTask}
      aria-label={t.newTask}
      disabled={paused}
      onClick={() => add()}
    >
      <Plus aria-hidden />
      <span>{t.newTask}</span>
    </Button>
  );
  return (
    <section
      className={s.tracker}
      lang={language}
      aria-label={t.tracker}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        if (chosen) select(null);
        else if (picking) pick(false);
        else if (filters.query) filter({ ...filters, query: "" });
        else return;
        e.preventDefault();
        e.stopPropagation();
      }}
    >
      <div className={s.main} inert={!!chosen}>
        {!chosen && failure && items.some((item) => item.id === failure.taskId) && (
          <div className={s.runError} role="alert">
            <button type="button" onClick={() => select({ id: failure.taskId })}>
              <AlertTriangle />
              {failure.message}
              <ChevronRight />
            </button>
          </div>
        )}
        <div className={s.banner} data-tabs={!items.length || mode === "goals"}>
          {items.length > 0 && mode !== "goals" && (
            <div className={s.goal} title={goal}>
              <Target />
              <b>{goal || t.allTeam}</b>
              {total > 0 && (
                <span title={t.complete} aria-label={[t.complete, done, t.of, total].join(" ")}>
                  {done} / {total}
                </span>
              )}
              {paused && <CirclePause aria-label={t.paused} />}
            </div>
          )}
          <div className={s.modes} role="group" aria-label={t.view}>
            {modes.map(([key, Icon]) => (
              <button
                key={key}
                type="button"
                aria-pressed={mode === key}
                onClick={() => {
                  show(key);
                  if (key === "people" && (filters.status === "done" || filters.status === "cancelled"))
                    filter({ ...filters, status: "" });
                  pick(false);
                }}
              >
                <Icon />
                {t[key]}
              </button>
            ))}
          </div>
          {items.length > 0 && mode !== "goals" && createTask}
        </div>
        {mode === "goals" ? (
          <Goals
            goal={goal}
            rows={rows}
            subgoals={subgoals}
            onGoal={onGoal}
            open={open}
            paused={paused}
            add={!guided && onChange ? add : undefined}
          />
        ) : !items.length ? (
          <section className={s.welcome}>
            <img className={s.orbit} src={orbit} alt="" draggable={false} />
            <h2>{t.empty}</h2>
            {createTask}
          </section>
        ) : (
          <>
            <div className={s.tools}>
              <label className={s.search}>
                <Search />
                <input
                  type="search"
                  placeholder={t.search}
                  aria-label={t.search}
                  value={filters.query}
                  onFocus={() => pick(false)}
                  onChange={(e) => filter({ ...filters, query: e.target.value })}
                />
                {filters.query && (
                  <button
                    type="button"
                    className={s.icon}
                    aria-label={t.clear}
                    onClick={() => filter({ ...filters, query: "" })}
                  >
                    <X />
                  </button>
                )}
              </label>
              <Button
                type="button"
                className={s.pick}
                aria-label={t.filters}
                aria-expanded={picking}
                data-active={active}
                onClick={() => pick(!picking)}
              >
                <SlidersHorizontal />
              </Button>
              <div className={s.filters} data-open={picking}>
                <Select
                  label={t.assignee}
                  value={filters.owner}
                  onChange={(owner) => filter({ ...filters, owner })}
                >
                  <option value="">{t.assignee}</option>
                  <option value={unassigned}>{t.unassigned}</option>
                  {directory.members.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.name}
                    </option>
                  ))}
                </Select>
                <Select
                  label={t.subscription}
                  value={filters.subscription}
                  onChange={(subscription) => filter({ ...filters, subscription })}
                >
                  <option value="">{t.subscription}</option>
                  <option value={unassigned}>{t.noSubscription}</option>
                  {directory.subscriptions.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.name}
                    </option>
                  ))}
                </Select>
                <Select
                  label={t.status}
                  value={filters.status}
                  onChange={(status) => filter({ ...filters, status: status as Filters["status"] })}
                >
                  <option value="">{t.status}</option>
                  {statuses
                    .filter((c) => mode !== "people" || (c !== "done" && c !== "cancelled"))
                    .map((c) => (
                      <option key={c} value={c}>
                        {t.states[c]}
                      </option>
                    ))}
                </Select>
                {narrowed && (!emptyList || picking) && (
                  <Button type="button" onClick={clear}>
                    {t.reset}
                  </Button>
                )}
                <Button type="button" className={s.apply} onClick={() => pick(false)}>
                  {t.show} · {rows.length}
                </Button>
              </div>
            </div>
            <div className={s.content} key={mode}>
              {emptyList ? (
                <div className={s.none}>
                  <SearchX aria-hidden />
                  <strong role="status">{narrowed ? t.noMatches : t.noWork}</strong>
                  {narrowed ? (
                    <Button onClick={clear}>{t.resetFilters}</Button>
                  ) : (
                    <Button onClick={() => show("list")}>{t.list}</Button>
                  )}
                </div>
              ) : mode === "board" ? (
                <Board
                  {...list}
                  status={filters.status}
                  jump={jump}
                  paused={paused}
                  onSelectStatus={(status) => filter({ ...filters, status })}
                />
              ) : mode === "list" ? (
                <Table {...list} />
              ) : (
                <People onTalk={onTalk} groups={groups} open={open} assign={assign} />
              )}
            </div>
          </>
        )}
      </div>
      {chosen && (
        <Panel
          key={chosen.id}
          item={chosen}
          today={today}
          subgoals={subgoals}
          canWrite={canWrite && running !== chosen.id}
          paused={paused}
          run={onRun ? request : undefined}
          onMeeting={meet}
          onSendToPhone={sendToPhone}
          runningTask={running}
          failure={failure?.taskId === chosen.id ? failure.message : undefined}
          index={index}
          draft={!!selected?.draft}
          assignOnly={!!selected?.assignOnly}
          guided={guided}
          close={() => select(null)}
          jump={jump}
          save={save}
        />
      )}
    </section>
  );
}
