import { useEffect, useId, useState, useRef, type FormEvent } from "react";
import {
  AlertTriangle,
  Bot,
  ArrowUpRight,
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
  ShieldCheck,
  SlidersHorizontal,
  Target,
  UserRoundPen,
  Users,
  X,
} from "lucide-react";
import type {
  AssignmentsProps,
  Directory,
  Member,
  TaskContribution,
  TaskDepartments,
  HandIn,
  WorkItem,
  Subgoal,
} from "@contract";
import {
  acceptItem,
  allowedStatuses,
  availableAgents,
  canAcceptTask,
  clean,
  columns,
  handedOff,
  directoryIndex,
  localToday,
  MAX_CRITERIA_CHARS,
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
import { Button, Checkbox, CutFrame, Select, Tabs } from "#controls";
import { AcceptClosed, AcceptControls } from "./AcceptancePanel";
import Goals from "./Goals";
import { Avatar, DifficultyBadge, DifficultySelect, Due, TaskMeta, Who, State } from "./TaskParts";
import TaskRun, { type Execution } from "./TaskRun";
import ReviewPanel from "./ReviewPanel";
import { postDecision } from "./decision";
import { assignReviewer, isDevelopment } from "./review";
import { RepositoryField, useRepositoryChoices } from "./RepositoryField";
import { boardSave, taskSubmitter, whenSaved, type SaveFailure } from "./repositories";
import { HandInStatus, withHandIn, type HandInRetry } from "./handIn";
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
        <DifficultyBadge difficulty={item.difficulty} />
        {item.acceptance && (
          <span className={s.acceptedBadge} title={t.acceptedTitle} aria-label={t.acceptedTitle}>
            <ShieldCheck aria-hidden />
          </span>
        )}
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
  owner: boolean;
  guided: boolean;
  close: () => void;
  save: (draft: WorkItem, statusSeen?: Status) => void | Promise<boolean>;
  loadDepartments?: TaskDepartments;
  accept: (item: WorkItem, contributions?: readonly TaskContribution[], withoutReview?: string) => void;
  /** The owner's «слить» or «оставить веткой»; absent when the viewer may not. */
  decide?: (taskId: string, value: "merge" | "keep", head: string) => void;
  /** F91: puts a development task on review; absent when the viewer may not. */
  review?: (taskId: string, reviewerId: string) => void;
  /** F91: runs the assigned reviewer's turn; absent when the host gives none. */
  runReview?: (taskId: string) => void;
  /** F91 R6: the host's words for a refused reviewer's turn (`AssignmentsProps.reviewRefusalPhrase`). */
  refusalPhrase?: AssignmentsProps["reviewRefusalPhrase"];
  directory: Directory;
  jump?: Jump;
  /** F07: the host's tools for a saved task's copy (its repository); none without the port. */
  copyTools?: AssignmentsProps["copyTools"];
  /** F91: retrying the hand-in of the task's prepared work, when the host offers it. */
  handIn?: HandInRetry;
};

/** F07: the copy tools wait while the work is paused, while this task runs or a save is under way, and
 * without the right to write. */
export function copyToolsLocked(state: { paused?: boolean; saving: boolean; running: boolean; canWrite: boolean }) {
  return !!state.paused || state.saving || state.running || !state.canWrite;
}
/** What the board writes over and through, read at the time of a write: a save or a retried hand-in may come after
 * a wait, so neither takes them from the render that started it. */
export type BoardNow = {
  current: {
    items: readonly WorkItem[];
    write?: (items: WorkItem[]) => void | Promise<boolean>;
    running?: string;
  };
};
/** The fields the person changed in a task's form; its executors are kept apart, as `OwnerMarks`. */
export type FormEdits = Partial<Omit<WorkItem, "ownerIds">>;
/** Whom the person ticked (true) or unticked (false). */
export type OwnerMarks = Record<string, boolean>;
/** A task's form: the task as it stands, with only what the person changed over it (a cleared field stays so). */
export function formOf(item: WorkItem, edits: FormEdits, owners: OwnerMarks = {}): WorkItem {
  const kept = item.ownerIds.filter((id) => owners[id] !== false);
  const added = Object.keys(owners).filter((id) => owners[id] && !kept.includes(id));
  return { ...item, ...edits, ownerIds: [...kept, ...added] };
}
/** What a field with nothing in it shows: an empty box, or the normal priority. */
const shown = (key: keyof FormEdits, value: unknown) => value ?? (key === "priority" ? "normal" : "");
/** The edits after a change: a value put back to what the board shows now is no edit. */
export function editsAfter(item: WorkItem, edits: FormEdits, next: FormEdits): FormEdits {
  const after = { ...edits, ...next };
  for (const key of Object.keys(next) as (keyof FormEdits)[])
    if (shown(key, next[key]) === shown(key, item[key])) delete after[key];
  return after;
}
export function ownersAfter(item: WorkItem, owners: OwnerMarks, id: string, ticked: boolean): OwnerMarks {
  const after = { ...owners, [id]: ticked };
  if (item.ownerIds.includes(id) === ticked) delete after[id];
  return after;
}
/** The status the board showed when the person chose theirs; none while no choice of theirs stands. */
export function statusSeenAfter(item: WorkItem, seen: Status | undefined, next: FormEdits): Status | undefined {
  if (next.status === undefined) return seen;
  return next.status === item.status ? undefined : item.status;
}
/**
 * Saves a task's form over the list as it stands; nothing while the board cannot write or the task runs. A status
 * chosen over `statusSeen` is not written over another one, so an accepted task is not rolled back.
 */
export function writeForm(
  now: BoardNow,
  draft: WorkItem,
  guided: boolean,
  done: () => void,
  statusSeen?: Status,
) {
  const { items, write, running } = now.current;
  if (!write || draft.id === running) return;
  const status = items.find((item) => item.id === draft.id)?.status;
  if (statusSeen && status && status !== statusSeen && status !== draft.status)
    throw new TaskError("statusChanged");
  return whenSaved(write(replaceItem(items, draft, guided, running)), done);
}
/** F91: writes a retried hand-in over the tasks as they are when its answer comes. */
export function writeHandIn(now: BoardNow, task: WorkItem, answer: HandIn): boolean | Promise<boolean> {
  const { items, write } = now.current;
  const next = withHandIn(items, task, answer);
  return next && write ? (write(next) ?? true) : false;
}
export function Panel({
  item,
  today,
  subgoals,
  index,
  canWrite,
  owner,
  guided,
  paused,
  close,
  save,
  accept,
  decide,
  review,
  runReview,
  refusalPhrase,
  directory,
  jump,
  draft,
  assignOnly,
  run,
  runningTask,
  failure,
  onMeeting,
  onSendToPhone,
  loadDepartments,
  copyTools,
  handIn,
}: PanelProps) {
  const t = useCopy(copy);
  const dueId = useId();
  const [editing, edit] = useState(draft || assignOnly);
  // Only what the person changed is kept: every other field is the task's own at the time it is shown or saved.
  const [edits, change] = useState<FormEdits>({});
  const [owners, mark] = useState<OwnerMarks>({});
  const [statusSeen, see] = useState<Status>();
  const form = formOf(item, edits, owners);
  const [error, fail] = useState<TaskError["key"] | "failed" | "missingGoal" | SaveFailure | null>(null);
  const [saving, setSaving] = useState(false);
  const ref = useRef<HTMLElement>(null);
  // What had the focus when a save began.
  const focused = useRef<HTMLElement | null>(null);
  const locked = guided || Boolean(item.action) || assignOnly;
  const statusOptions = allowedStatuses(draft ? undefined : item, runningTask === item.id);
  const canAccept = canAcceptTask(item, { owner, locked, draft, canWrite });
  const people = [...index.people.values()];
  // F07: a new task may be given a repository its department allows (read when the form opens).
  const repositories = useRepositoryChoices(loadDepartments, draft && !locked);
  // One save per press; closing the form cancels the request still under way.
  const [submitter] = useState(taskSubmitter);
  useEffect(() => () => submitter.cancel(), [submitter]);
  const goalTitle = subgoals.find((g) => g.id === item.goalId)?.title;
  const patch = (next: FormEdits) => {
    change((prev) => editsAfter(item, prev, next));
    see((prev) => statusSeenAfter(item, prev, next));
    fail(null);
  };
  const tick = (id: string, ticked: boolean) => {
    mark((prev) => ownersAfter(item, prev, id, ticked));
    fail(null);
  };
  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!canWrite || saving) return;
    if (form.goalId && !subgoals.some((g) => g.id === form.goalId)) return fail("missingGoal");
    focused.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setSaving(true);
    try {
      // A refusal leaves the form as it is: the draft and its repository stay to be corrected.
      const refused = await submitter.submit(form, {
        draft,
        save: (next) => save(next, statusSeen),
        load: loadDepartments,
      });
      if (refused === "busy" || refused === "cancelled") return;
      if (refused) return fail(refused);
      edit(false);
    } catch (e) {
      // The choice is dropped, so the form shows the status the task has now; everything else typed stays.
      if (e instanceof TaskError && e.key === "statusChanged") {
        change((prev) => {
          const next = { ...prev };
          delete next.status;
          return next;
        });
        see(undefined);
      }
      fail(e instanceof TaskError ? e.key : "failed");
    } finally {
      setSaving(false);
    }
  }
  // `inert` takes the focus off a field for the time of a save. It goes back once the fields are open again (not in
  // `finally`, where they are still inert), unless the person has moved to something else meanwhile.
  useEffect(() => {
    if (saving) return;
    const was = focused.current;
    focused.current = null;
    const now = document.activeElement;
    if (was?.isConnected && (!now || now === document.body)) was.focus({ preventScroll: true });
  }, [saving]);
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
          <form onSubmit={(e) => void submit(e)} className={s.form} noValidate>
            <div className={s.scroll} inert={saving}>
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
                  <label>
                    {t.criteria}
                    <textarea
                      maxLength={MAX_CRITERIA_CHARS}
                      rows={2}
                      placeholder={t.criteriaPlaceholder}
                      value={form.acceptanceCriteria ?? ""}
                      onChange={(e) =>
                        patch({ acceptanceCriteria: e.target.value || undefined })
                      }
                    />
                  </label>
                  {(subgoals.length > 0 || form.goalId) && (
                    <label>
                      {t.subgoal}
                      <Select
                        aria-label={t.subgoal}
                        value={form.goalId ?? ""}
                        onChange={(id) => patch({ goalId: id || undefined })}
                        options={[{ value: "", label: t.noSubgoal }, ...subgoals.map((g) => ({ value: g.id, label: g.title }))]}
                      />
                    </label>
                  )}
                  {draft && (
                    <RepositoryField
                      choices={repositories}
                      value={form.repository}
                      disabled={!canWrite || saving}
                      onChange={(repository) => patch({ repository })}
                    />
                  )}
                  <Checkbox
                    className={s.tick}
                    checked={!!form.code || !!form.repository}
                    disabled={!canWrite || saving || locked || !!form.repository}
                    onChange={(e) => patch({ code: e.target.checked || undefined })}
                  >
                    {t.withCode}
                  </Checkbox>
                  <div className={s.trio}>
                    <label>
                      {t.status}
                      <Select
                        aria-label={t.taskStatus}
                        value={form.status}
                        onChange={(status) => patch({ status: status as Status })}
                        options={[
                          ...(statusOptions.includes(form.status) ? [] : [{ value: form.status, label: t.states[form.status], disabled: true }]),
                          ...statusOptions.map((code) => ({ value: code, label: t.states[code] })),
                        ]}
                      />
                    </label>
                    <label>
                      {t.priority}
                      <Select
                        aria-label={t.priority}
                        value={form.priority ?? "normal"}
                        onChange={(v) => patch({ priority: v as WorkItem["priority"] })}
                        options={[
                          { value: "normal", label: t.normal },
                          { value: "high", label: t.high },
                        ]}
                      />
                    </label>
                    <DifficultySelect
                      value={form.difficulty}
                      onChange={(difficulty) => patch({ difficulty })}
                    />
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
                    <Checkbox
                      className={s.choice}
                      key={m.id}
                      checked={form.ownerIds.includes(m.id)}
                      onChange={(e) => tick(m.id, e.target.checked)}
                    >
                      <Avatar person={m} />
                      <span>
                        <strong>{m.name}</strong>
                        <small>
                          {[m.kind === "human" ? t.person : t.agent, m.role].filter(Boolean).join(" · ")}
                        </small>
                      </span>
                    </Checkbox>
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
              <Button type="submit" variant="primary" disabled={!canWrite || saving}>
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
              <TaskMeta item={item} today={today} index={index} />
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
              {isDevelopment(item) && !draft && (
                <ReviewPanel
                  item={item}
                  index={index}
                  directory={directory}
                  onAssign={review && canWrite && !item.acceptance ? (id) => review(item.id, id) : undefined}
                  onDecide={decide && canWrite && !item.acceptance ? (value, head) => decide(item.id, value, head) : undefined}
                  onRun={runReview && canWrite && !item.acceptance ? () => runReview(item.id) : undefined}
                  running={!!runningTask}
                  refusalPhrase={refusalPhrase}
                />
              )}
              {!draft &&
                item.repository &&
                copyTools?.(
                  item,
                  copyToolsLocked({ paused, saving, running: runningTask === item.id, canWrite }),
                )}
              {!draft && (
                <HandInStatus
                  item={item}
                  retry={handIn}
                  locked={!!paused || runningTask === item.id || !canWrite}
                />
              )}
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
                      change({});
                      mark({});
                      see(undefined);
                      fail(null);
                      edit(true);
                    }}
                  >
                    <Pencil />
                    {locked ? t.assign : t.edit}
                  </Button>
                )}
                {canAccept && (
                  isDevelopment(item) ? (
                    <AcceptClosed />
                  ) : (
                    <AcceptControls
                      item={item}
                      index={index}
                      disabled={!!runningTask}
                      onAccept={(contributions, withoutReview) => {
                        try {
                          accept(item, contributions, withoutReview);
                        } catch (e) {
                          fail(e instanceof TaskError ? e.key : "failed");
                        }
                      }}
                      onError={(key) => fail(key)}
                    />
                  )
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
  owner,
  onChange: localChange,
  onSave,
  onAction,
  onTalk,
  onRun,
  onReturn,
  onMeeting,
  onSendToPhone,
  loadDepartments,
  copyTools,
  retryHandIn,
  reviewRefusalPhrase,
  openId,
  onOpen,
}: AssignmentsProps & {
  /** The task of the address: its card is open; `onOpen` tells the address which card the user opens. */
  openId?: string;
  onOpen?: (id: string | undefined) => void;
}) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const today = useLocalToday();
  const [mode, show] = useState<Mode>("board");
  const [filters, filter] = useState<Filters>(clean);
  const [picking, pick] = useState(false);
  const [pending, setPending] = useState<string>();
  const [failure, setFailure] = useState<{ taskId: string; message: string }>();
  const requesting = useRef(false);
  const running = pending;
  const [selected, select] = useState<{ id: string; draft?: WorkItem; assignOnly?: boolean } | null>(
    openId ? { id: openId } : null,
  );
  // Back and forward change the address's task; a card the user opens or closes changes the address.
  useEffect(() => select((now) => (now?.id === openId ? now : openId ? { id: openId } : null)), [openId]);
  useEffect(() => onOpen?.(selected?.draft ? undefined : selected?.id), [selected?.id, selected?.draft]);
  const chosen = selected?.draft ?? items.find((t) => t.id === selected?.id);
  const index = directoryIndex(directory, items);
  const rows = visibleRows(items, index, mode === "goals" ? clean : filters, language);
  const { done, total } = progressOf(items);
  const active = Boolean(filters.owner || filters.status || filters.subscription);
  const narrowed = active || Boolean(filters.query.trim());
  // The host's onSave answers whether the project took the list; an older host has only the canon onChange.
  const write = boardSave(onSave, localChange);
  const canWrite = !!write && !paused;
  const latest = useRef<BoardNow["current"]>({ items, write, running });
  latest.current = { items, write, running };
  const handIn: HandInRetry | undefined =
    retryHandIn && write
      ? {
          ask: retryHandIn,
          apply: (task, answer) => writeHandIn(latest, task, answer),
        }
      : undefined;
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
  async function request(agentId: string, remark?: string) {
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
      await (remark ? onReturn?.(taskId, agentId, remark) : onRun(taskId, agentId));
    } catch (e) {
      const message = e instanceof Error ? e.message : typeof e === "string" ? e : "";
      setFailure({ taskId, message: message.trim() || t.runFailed });
    } finally {
      requesting.current = false;
      setPending(undefined);
    }
  }
  async function decide(taskId: string, value: "merge" | "keep", head: string) {
    setFailure(undefined);
    try {
      await postDecision(taskId, value, head);
    } catch (e) {
      setFailure({ taskId, message: e instanceof Error && e.message ? e.message : t.runFailed });
    }
  }
  /** F91: the reviewer's turn, like a run: one at a time, its failure shown on the task. */
  async function reviewRun(taskId: string) {
    const reviewerId = items.find((t) => t.id === taskId)?.review?.reviewerId;
    if (!onRun || !reviewerId || paused || guided || running || requesting.current) return;
    requesting.current = true;
    setPending(taskId);
    setFailure(undefined);
    try {
      await onRun(taskId, reviewerId);
    } catch (e) {
      const message = e instanceof Error ? e.message : typeof e === "string" ? e : "";
      setFailure({ taskId, message: message.trim() || t.runFailed });
    } finally {
      requesting.current = false;
      setPending(undefined);
    }
  }
  const save = (draft: WorkItem, statusSeen?: Status): void | Promise<boolean> => {
    if (!canWrite || !selected) return;
    const { draft: isNew, assignOnly } = selected;
    // A refused save keeps the panel and its draft open; one that went through closes it as before.
    const done = () => {
      if (isNew) clear();
      const showDetails = onRun && !guided && !assignOnly && availableAgents(draft, index).length > 0;
      select(showDetails ? { id: draft.id } : null);
    };
    return writeForm(latest, draft, guided || !!assignOnly, done, statusSeen);
  };
  const ownerCanAccept = owner === true;
  const accept = (target: WorkItem, contributions?: readonly TaskContribution[], withoutReview?: string) => {
    if (!canWrite || !ownerCanAccept || !selected || target.id === running) return;
    const outcome: unknown = write(acceptItem(items, target, contributions, withoutReview));
    // An acceptance closes the panel as before; a refusal is the host's to show (it puts its list back).
    if (outcome instanceof Promise) outcome.catch(() => undefined);
    select(null);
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
  // A new goal closes the card and the filters; the first one does not, or the address's task would close.
  const shownGoal = useRef(goal);
  useEffect(() => {
    if (shownGoal.current === goal) return;
    shownGoal.current = goal;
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
  const createTask = !guided && write && (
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
          <Tabs className={s.modes} aria-label={t.view}>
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
          </Tabs>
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
            add={!guided && write ? add : undefined}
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
                  aria-label={t.assignee}
                  className={s.filter}
                  value={filters.owner}
                  onChange={(owner) => filter({ ...filters, owner })}
                  options={[
                    { value: "", label: t.assignee },
                    { value: unassigned, label: t.unassigned },
                    ...directory.members.map((m) => ({ value: m.id, label: m.name })),
                  ]}
                />
                <Select
                  aria-label={t.subscription}
                  className={s.filter}
                  value={filters.subscription}
                  onChange={(subscription) => filter({ ...filters, subscription })}
                  options={[
                    { value: "", label: t.subscription },
                    { value: unassigned, label: t.noSubscription },
                    ...directory.subscriptions.map((m) => ({ value: m.id, label: m.name })),
                  ]}
                />
                <Select
                  aria-label={t.status}
                  className={s.filter}
                  value={filters.status}
                  onChange={(status) => filter({ ...filters, status: status as Filters["status"] })}
                  options={[
                    { value: "", label: t.status },
                    ...statuses
                      .filter((c) => mode !== "people" || (c !== "done" && c !== "cancelled"))
                      .map((c) => ({ value: c, label: t.states[c] })),
                  ]}
                />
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
          owner={ownerCanAccept}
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
          accept={accept}
          decide={ownerCanAccept && write ? (taskId, value, head) => void decide(taskId, value, head) : undefined}
          review={ownerCanAccept && write ? (taskId, reviewerId) => write(assignReviewer(items, taskId, reviewerId)) : undefined}
          runReview={ownerCanAccept && onRun ? (taskId) => void reviewRun(taskId) : undefined}
          refusalPhrase={reviewRefusalPhrase}
          directory={directory}
          loadDepartments={loadDepartments}
          copyTools={copyTools}
          handIn={handIn}
        />
      )}
    </section>
  );
}
