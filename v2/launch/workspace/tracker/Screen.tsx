import { useEffect, useRef, useState } from 'react';
import { useT } from '../../../../apps/web/src/i18n';
import { query, useBoard, Failure, type Board, type Goal } from './api';
import { errorText, GoalForm, Planner, type Commit } from './Forms';
import './tracker.css';

type Mode = 'edit' | 'expand' | 'assign' | 'report' | 'plan' | 'reopen' | null;
function Progress({ goal }: { goal: Goal }) {
  const w = useT().goalWorkspace;
  return (
    <div className="goal-progress">
      <span>{w.verified(goal.done, goal.total)}</span>
      <progress aria-label={w.progress} value={goal.done} max={goal.total} />
    </div>
  );
}

export default function TrackerScreen({
  remote,
  providerNames,
}: {
  remote: boolean;
  providerNames: Record<string, string>;
}) {
  const w = useT().goalWorkspace,
    { board, receive, refresh, unavailable } = useBoard();
  const [selected, select] = useState(''),
    [mode, setMode] = useState<Mode>(null),
    [error, fail] = useState(''),
    [busy, work] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const lock = useRef(false);
  const goal = board?.goals.find((g) => g.id === selected) || board?.goals[0];
  const children = goal ? board!.goals.filter((g) => g.parent === goal.id) : [];
  const parent = goal?.parent ? board!.goals.find((g) => g.id === goal.parent) : null;
  useEffect(() => {
    heading.current?.focus({ preventScroll: true });
  }, [goal?.id]);
  function open(id: string) {
    select(id);
    setMode(null);
    fail('');
  }
  const commit: Commit = async (change, version) => {
    if (lock.current) return false;
    lock.current = true;
    work(true);
    fail('');
    try {
      const next = await query<Board>({ ...change, version });
      receive(next);
      return true;
    } catch (e) {
      fail(errorText(w, e));
      if (e instanceof Failure && e.status === 409) await refresh();
      return false;
    } finally {
      lock.current = false;
      work(false);
    }
  };
  const editable = goal && goal.state !== 'done' && !goal.assignee && !goal.result && board?.canManage;
  const action = (id: Exclude<Mode, null>, label: string, primary = false) => (
    <button
      type="button"
      data-action={id}
      className={primary ? 'primary' : undefined}
      onClick={() => {
        setMode(id);
        fail('');
      }}
      disabled={busy}
    >
      {label}
    </button>
  );
  const cancel = () => {
    setMode(null);
    fail('');
  };
  return (
    <section id="goal-tracker" className="workspace-sheet" aria-labelledby="goal-title">
      {parent && (
        <button className="goal-back" onClick={() => open(parent.id)}>
          <span aria-hidden="true">‹</span> {parent.title}
        </button>
      )}
      <header className="goal-header">
        <div>
          <p className="goal-scope">{parent ? w.milestone : w.company}</p>
          <h1 id="goal-title" tabIndex={-1} ref={heading}>
            {goal?.title || (board ? w.empty : w.loading)}
          </h1>
        </div>
        {goal && (
          <span className="goal-state" data-state={goal.state}>
            {w.states[goal.state]}
          </span>
        )}
      </header>
      {unavailable && (
        <div role="alert">
          {w.offline} <button onClick={() => void refresh()}>{w.retry}</button>
        </div>
      )}
      {error && (
        <p role="alert" className="goal-error">
          {error}
        </p>
      )}
      {board &&
        !goal &&
        (board.canManage ? <GoalForm board={board} mode="create" commit={commit} busy={busy} /> : <p>{w.waitOwner}</p>)}
      {board && goal && (
        <>
          {goal.criterion && (
            <p className="goal-criterion">
              <strong>{w.check}</strong>
              {goal.criterion}
            </p>
          )}
          <Progress goal={goal} />
          {goal.assignee && (
            <p>
              {w.assignee} · {board.agents?.find((a) => a.id === goal.assignee)?.name || goal.assignee}
            </p>
          )}
          {goal.pending && <p role="status">{w.deliveryPending}</p>}
          {!!goal.reviews?.length && (
            <div className="goal-result">
              <h2>{w.feedback}</h2>
              <p>{goal.reviews.at(-1)?.feedback}</p>
              <details>
                <summary>{w.reviewHistory}</summary>
                <ol>
                  {goal.reviews.map((v, i) => (
                    <li key={i}>
                      <p>{v.result}</p>
                      <p>{v.feedback}</p>
                    </li>
                  ))}
                </ol>
              </details>
            </div>
          )}
          {goal.result && (
            <section className="goal-result">
              <h2>{w.result}</h2>
              <p>{goal.result}</p>
            </section>
          )}
          {children.length > 0 && (
            <section>
              <h2>{w.steps}</h2>
              <ul className="goal-list">
                {children.map((child) => (
                  <li key={child.id}>
                    <button onClick={() => open(child.id)}>
                      <span className="goal-mark" data-state={child.state} aria-hidden="true">
                        {child.state === 'done' ? '✓' : ''}
                      </span>
                      <span className="goal-row-title">{child.title}</span>
                      <small>{child.total > 1 ? w.verified(child.done, child.total) : w.states[child.state]}</small>
                      <span aria-hidden="true">›</span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          )}
          {mode === 'plan' ? (
            <Planner
              board={board}
              goal={goal}
              commit={commit}
              busy={busy}
              cancel={cancel}
              providerNames={providerNames}
            />
          ) : mode ? (
            <GoalForm
              key={goal.id + mode}
              board={board}
              goal={goal}
              mode={mode}
              commit={commit}
              busy={busy}
              cancel={cancel}
            />
          ) : (
            <div className="goal-actions">
              {editable && goal.state === 'ready' && !!board.providers?.length && action('plan', w.plan, true)}
              {editable && action('expand', w.add, children.length > 0 || !board.providers?.length)}
              {goal.state === 'review' && board.canManage && (
                <>
                  <button
                    className="primary"
                    data-action="accept"
                    disabled={busy}
                    onClick={() => void commit({ action: 'accept', goal: goal.id }, board.version)}
                  >
                    {w.accept}
                  </button>
                  {action('reopen', w.returnWork)}
                </>
              )}
              {board.canManage && goal.state === 'ready' && goal.criterion && action('assign', w.assign)}
              {goal.canReport && action('report', w.report, goal.state === 'assigned')}
              {editable && action('edit', w.edit)}
            </div>
          )}
          {editable && !children.length && !board.providers?.length && !mode && (
            <p className="goal-model-note">
              {w.modelHelp} {!remote && <a href="#plans">{w.connections}</a>}
            </p>
          )}
        </>
      )}
    </section>
  );
}
