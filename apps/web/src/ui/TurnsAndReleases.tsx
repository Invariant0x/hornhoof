import { useId, useState } from 'react';
import { deptLabel, errorText, useLanguage, useT, type Messages } from '../i18n';
import { useTurns, useTurnTasks } from '../tasks';
import { ALL_DEPARTMENTS, byRelease, inDepartment, NO_DEPARTMENT, type Preparing, type Released } from '../releases';
import { taskTrees, type TaskTree } from '../task-tree';
import type { TaskDepartments, TaskLine, TurnDeadline, TurnDeadlineCi, TurnView } from '../types';
import { Backlog } from './Backlog';
import { Field } from './Field';
import { Busy, Hold, useLoad, type LoadPart } from './Loading';
import { BoardSection, Fold, GoalRows, Progress, SplitGoals, type CardRows } from './TaskBoard';

type Choice = { id: string; label: string };

/* The departments to pick from: all of them, each department, and for people with the whole company the orchestrator's
   own work. */
function choicesOf(t: Messages, places: TaskDepartments | undefined): Choice[] {
  if (!places) return [];
  const departments = places.departments.map(d => ({ id: d.id, label: deptLabel(t, d) }));
  return [{ id: ALL_DEPARTMENTS, label: t.tasks.board.allDepartments }, ...departments, ...(places.whole ? [{ id: NO_DEPARTMENT, label: t.tasks.board.orchestrator }] : [])];
}

function DepartmentPicker({ choices, value, onChange }: { choices: Choice[]; value: string; onChange: (id: string) => void }) {
  const t = useT();
  return (
    <Field label={t.tasks.department}>
      {p => (
        <select {...p} value={value} onChange={e => onChange(e.target.value)}>
          {choices.map(c => <option key={c.id} value={c.id}>{c.label}</option>)}
        </select>
      )}
    </Field>
  );
}

/* What a turn is for and the words it came from on click. */
function TurnAbout({ turn }: { turn: TurnView }) {
  const t = useT();
  return (
    <div className="grp-head">
      <b className="grp-title" dir="auto">{turn.title}</b>
      {turn.goal && turn.goal !== turn.title && <span className="muted" dir="auto">{turn.goal}</span>}
      {turn.messages.length > 0 && (
        <details className="turn-words">
          <summary>{t.tasks.words(turn.messages.length)}</summary>
          {turn.messages.map((m, i) => (
            <blockquote key={`${i}-${m.at}`}>
              <cite dir="auto">{m.by}</cite>
              <p dir="auto">{m.text}</p>
            </blockquote>
          ))}
        </details>
      )}
    </div>
  );
}

type Deadline = Messages['tasks']['board']['deadline'];

/* What CI said of the head of the turn's branch, in the person's words where the state is one Hornhoof knows. */
function ciWords(d: Deadline, ci: TurnDeadlineCi): string {
  if (!ci.commit || ci.line === undefined) return stateWords(d, ci.state);
  const sha = ci.commit.slice(0, 8);
  const check = ci.check ?? '';
  const line = ci.line;
  const said: Record<string, () => string> = { red: () => d.ciRed(check, sha), pending: () => d.ciPending(check, sha), absent: () => d.ciAbsent(sha), green: () => d.ciGreen(sha), none: () => d.ciNone };
  return (said[ci.state] ?? (() => d.ciOther(line)))();
}

/* The state alone, for a person who does not run the department: no commit, check or line comes to them (#2437 Security). */
function stateWords(d: Deadline, state: string): string {
  const said: Record<string, string> = { ...d.ciState, none: d.ciNone };
  return said[state] ?? d.ciState.other;
}

/* A link to the check only where it is a web address of its host. */
const checkLink = (url: string | undefined): string | null => (url && /^https:\/\//.test(url) ? url : null);

function DeadlineCi({ ci }: { ci: TurnDeadlineCi }) {
  const d = useT().tasks.board.deadline;
  const link = checkLink(ci.url);
  return (
    <p className="turn-deadline-ci" dir="auto">
      {ciWords(d, ci)}
      {link && <> <a href={link} target="_blank" rel="noreferrer">{d.ciLink}</a></>}
    </p>
  );
}

/* #2437: when the turn runs past its department's limit; once it did, the task that releases what was accepted into it and why
   the release waits. */
function TurnDeadlineLine({ deadline, rows }: { deadline: TurnDeadline | null | undefined; rows: CardRows }) {
  const t = useT();
  const { language } = useLanguage();
  if (!deadline) return null;
  const d = t.tasks.board.deadline;
  const when = new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(deadline.at));
  if (!deadline.passed) return <p className="muted turn-deadline" dir="auto">{d.due(when, deadline.hours)}</p>;
  const task = deadline.task;
  return (
    <div className="turn-deadline passed">
      <p dir="auto">{d.passed(when, deadline.hours)}</p>
      {task ? <button className="linkish" type="button" dir="auto" onClick={() => rows.onOpenTask(task.id)}>{d.task(task.number)}</button> : <p className="muted" dir="auto">{d.noTask}</p>}
      {deadline.ci && <DeadlineCi ci={deadline.ci} />}
    </div>
  );
}

/* The goals still going, then those of the pages read that went into the turn, the newest first. */
function withPage(going: TaskTree[], lines: TaskLine[]): TaskTree[] {
  const ids = new Set(going.map(g => g.task.id));
  return [...going, ...taskTrees(lines).filter(g => !ids.has(g.task.id)).sort((a, b) => b.task.number - a.task.number)];
}

function GoalsDone({ done, total }: { done: number; total: number }) {
  const t = useT();
  return total > 0 ? <Progress done={done} total={total} label={t.tasks.board.goalsDone(done, total)} wide /> : null;
}

/* How many goals that went into a turn show at once, and how many more each ask brings. */
const PAGE = 50;

type Shown = { goals: TaskTree[]; done: number; older: boolean };

/* The goals to show: those still going, then what went into the turn, the newest first. From the pages the server gave, or,
   where it gave none, as an older server does, from the tasks the screen has, a page at a time. */
function shownGoals(going: TaskTree[], listed: TaskTree[], page: ReturnType<typeof useTurnTasks>, shown: number): Shown {
  if (!page.loaded) return { goals: [...going, ...listed.slice(0, shown)], done: listed.length, older: listed.length > shown };
  const goals = withPage(going, page.lines);
  return { goals, done: page.total ?? goals.length - going.length, older: page.next !== null };
}

/* #2437: the goals of a turn, a page at a time with a button for older ones, so a long turn opens as fast as a short one.
   listed: what went into it among the tasks the screen has. progress: how many of them are done, for the turn getting
   ready. */
function TurnGoals({ turn, going, listed, rows, progress = false }: { turn: TurnView; going: TaskTree[]; listed: TaskTree[]; rows: CardRows; progress?: boolean }) {
  const t = useT();
  const page = useTurnTasks(turn.id);
  const [shown, setShown] = useState(PAGE);
  const view = shownGoals(going, listed, page, shown);
  const more = () => (page.loaded ? void page.loadMore() : setShown(shown + PAGE));
  return (
    <>
      {progress && <GoalsDone done={view.done} total={going.length + view.done} />}
      {view.goals.length > 0 ? <GoalRows goals={view.goals} rows={rows} /> : <p className="muted" dir="auto">{t.tasks.board.noneInTurn}</p>}
      {view.older && <button className="btn" type="button" disabled={page.busy} onClick={more}>{t.tasks.board.olderGoals(view.goals.length - going.length, view.done)}</button>}
      {page.loaded && page.failure !== null && <p className="alert" role="alert" dir="auto">{errorText(t, page.failure)}</p>}
    </>
  );
}

/* The next release of a department: what it is, when it is due, how many of its goals are done, and its goals in short lines.
   Its version is set by the tag it comes out with, so until then it names the release it follows. */
function NextRelease({ next, department, rows }: { next: Preparing; department: string | null; rows: CardRows }) {
  const t = useT();
  const { turn, going, done } = next;
  return (
    <BoardSection heading={t.tasks.board.preparing(turn.number, turn.baseVersion, department)}>
      <p className="muted" dir="auto">{t.tasks.board.nextWhy}</p>
      <TurnDeadlineLine deadline={turn.deadline} rows={rows} />
      <TurnAbout turn={turn} />
      <TurnGoals turn={turn} going={going} listed={done} rows={rows} progress />
    </BoardSection>
  );
}

/* A release out already, folded to one line with how many tasks went into it. */
function ReleasedTurn({ release, department, rows }: { release: Released; department: string | null; rows: CardRows }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const { turn, trees: went } = release;
  return (
    <div className="release-fold">
      <Fold open={open} onToggle={() => setOpen(!open)}>
        <b dir="auto">{t.tasks.board.released(turn.number, turn.version, department)}</b> <span className="muted" dir="auto">{t.tasks.board.relCount(went.length)}</span>
      </Fold>
      {open && <TurnGoals turn={turn} going={[]} listed={went} rows={rows} />}
    </div>
  );
}

const SHOWS = ['releases', 'outside'] as const;
type Show = (typeof SHOWS)[number];

/* Releases, or the work outside every release. */
function ShowPicker({ value, onChange }: { value: Show; onChange: (show: Show) => void }) {
  const t = useT();
  const name = useId();
  const label = { releases: t.tasks.board.showReleases, outside: t.tasks.board.showOutside };
  return (
    <fieldset className="segments rel-show">
      <legend>{t.tasks.board.show}</legend>
      {SHOWS.map(show => (
        <label key={show} className={show === value ? 'on' : ''}>
          <input type="radio" name={name} value={show} checked={show === value} onChange={() => onChange(show)} />
          {label[show]}
        </label>
      ))}
    </fieldset>
  );
}

/* The tasks waiting in a queue for a turn with a free slot, a batch for each turn ahead, each in its place in the queue. */
function queueBatches(tasks: TaskLine[]): { ahead: number; trees: TaskTree[] }[] {
  const waiting = tasks.filter(task => task.queue).sort((a, b) => a.queue!.position - b.queue!.position);
  const ahead = [...new Set(waiting.map(task => task.queue!.ahead))].sort((a, b) => a - b);
  /* taskTrees puts roots in number order; a batch keeps the queue's own order. */
  const place = (tree: TaskTree) => tree.task.queue?.position ?? Number.MAX_SAFE_INTEGER;
  return ahead.map(n => ({ ahead: n, trees: taskTrees(waiting.filter(task => task.queue!.ahead === n)).sort((a, b) => place(a) - place(b)) }));
}

/* What waits for a turn with a free slot: why, and a section for each turn ahead. */
function QueueSections({ tasks, rows }: { tasks: TaskLine[]; rows: CardRows }) {
  const t = useT();
  const queue = queueBatches(tasks);
  return (
    <>
      {queue.length > 0 && <p className="muted" dir="auto">{t.tasks.board.queueWhy}</p>}
      {queue.map(batch => (
        <BoardSection key={batch.ahead} heading={t.tasks.board.queueHeading(batch.ahead)}>
          <GoalRows goals={batch.trees} rows={rows} />
        </BoardSection>
      ))}
    </>
  );
}

/* The name of each turn's department while turns of several are in view, as every department numbers its own. */
function departmentOfTurns(t: Messages, places: TaskDepartments | undefined, turns: TurnView[]): (turn: TurnView) => string | null {
  const several = new Set(turns.map(turn => turn.departmentId)).size > 1;
  return turn => {
    const place = several ? places?.departments.find(d => d.id === turn.departmentId) : undefined;
    return place ? deptLabel(t, place) : null;
  };
}

/* Turns and releases: what a turn is, the next release of each department getting ready with its goals counted, and the
   releases out already, folded; or, on its own choice, the work outside every release. Then the list for later turns of a
   department of the person's own. */
function Releases({ tasks, turns, rows, department, places }: { tasks: TaskLine[]; turns: TurnView[]; rows: CardRows; department: string; places: TaskDepartments | undefined }) {
  const t = useT();
  const [show, setShow] = useState<Show>('releases');
  /* A task in the queue belongs to no turn yet: it is listed by the turn it waits for, never among the goals of the one getting ready. */
  const { preparing, outside, released } = byRelease(tasks.filter(task => !task.queue), turns, rows.asksYou);
  const mine = places?.departments.filter(d => d.mine) ?? [];
  const nameOf = departmentOfTurns(t, places, [...preparing, ...released].map(each => each.turn));
  return (
    <>
      <p className="muted" dir="auto">{t.tasks.board.relsWhy}</p>
      <ShowPicker value={show} onChange={setShow} />
      {show === 'outside' ? (
        <>
          <p className="muted" dir="auto">{t.tasks.board.outsideAbout}</p>
          <SplitGoals split={outside} rows={rows} empty={t.tasks.board.noneOutside} />
        </>
      ) : (
        <>
          {!preparing.length && !released.length && <p className="muted" dir="auto">{t.tasks.board.nothingYet}</p>}
          {preparing.map(next => <NextRelease key={next.turn.id} next={next} department={nameOf(next.turn)} rows={rows} />)}
          <QueueSections tasks={tasks} rows={rows} />
          {released.length > 0 && (
            <BoardSection heading={t.tasks.board.closedReleases}>
              {released.map(release => <ReleasedTurn key={release.turn.id} release={release} department={nameOf(release.turn)} rows={rows} />)}
            </BoardSection>
          )}
          {mine.some(d => d.id === department) ? <Backlog departmentId={department} /> : mine.length > 0 && <p className="muted" dir="auto">{t.tasks.board.pickDepartment}</p>}
        </>
      )}
    </>
  );
}

/* Turns and releases of the departments the person reads: one department of them, or all of them. */
/* The turns and their releases, once the tasks and the turns both came: until then their room holds the indicator. tasks: the
   tracker's tasks as a part of its load. */
export function TurnsAndReleases({ tasks: part, places, rows }: { tasks: LoadPart; places: TaskDepartments | undefined; rows: CardRows }) {
  const t = useT();
  const { turns, failure, load: loadTurns } = useTurns();
  const load = useLoad([part, { data: turns, failure, load: loadTurns }]);
  const tasks = part.data as TaskLine[] | undefined;
  const [picked, setPicked] = useState(ALL_DEPARTMENTS);
  const choices = choicesOf(t, places);
  const department = choices.some(c => c.id === picked) ? picked : ALL_DEPARTMENTS;
  const shown = inDepartment(tasks ?? [], department);
  const shownTurns = (turns ?? []).filter(turn => department === ALL_DEPARTMENTS || turn.departmentId === department);
  return (
    <section className="board tr-releases" aria-label={t.tracker.side.turns}>
      {choices.length > 1 && <div className="board-tools"><DepartmentPicker choices={choices} value={department} onChange={setPicked} /></div>}
      {turns && failure !== null && <p className="alert" role="alert" dir="auto">{errorText(t, failure)}</p>}
      <Hold load={load}>{load.phase === 'done' ? <Releases tasks={shown} turns={shownTurns} rows={rows} department={department} places={places} /> : <Busy ring={load.ring} />}</Hold>
    </section>
  );
}
