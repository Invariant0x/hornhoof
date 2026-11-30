import { useId, useState } from 'react';
import { deptLabel, errorText, useT, type Messages } from '../i18n';
import { useTurns } from '../tasks';
import { ALL_DEPARTMENTS, byRelease, inDepartment, NO_DEPARTMENT, type Preparing, type Released } from '../releases';
import { taskTrees, type TaskTree } from '../task-tree';
import type { TaskDepartments, TaskLine, TurnView } from '../types';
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

/* The next release of a department: what it is, how many of its goals are done, and its goals in short lines. Its version is
   set by the tag it comes out with, so until then it names the release it follows. */
function NextRelease({ next, department, rows }: { next: Preparing; department: string | null; rows: CardRows }) {
  const t = useT();
  const { turn, going, done } = next;
  const total = going.length + done.length;
  return (
    <BoardSection heading={t.tasks.board.preparing(turn.number, turn.baseVersion, department)}>
      <p className="muted" dir="auto">{t.tasks.board.nextWhy}</p>
      <TurnAbout turn={turn} />
      {total > 0 && <Progress done={done.length} total={total} label={t.tasks.board.goalsDone(done.length, total)} wide />}
      {total > 0 ? <GoalRows goals={[...going, ...done]} rows={rows} /> : <p className="muted" dir="auto">{t.tasks.board.noneInTurn}</p>}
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
      {open && <GoalRows goals={went} rows={rows} />}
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
