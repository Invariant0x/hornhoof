import { useEffect, useState, type FormEvent } from 'react';
import { useLanguage, useT } from '../../../../apps/web/src/i18n';
import { propose, Failure, type Board, type Goal, type Proposal } from './api';

export type Commit = (change: object, version: number) => Promise<boolean>;
type Words = ReturnType<typeof useT>['goalWorkspace'];
type FormProps = { board: Board; goal?: Goal; commit: Commit; cancel?: () => void; busy: boolean };
export function errorText(words: Words, e: unknown) {
  if (e instanceof Failure) {
    if (e.status === 409) return words.conflict;
    if (e.status === 400) return words.invalid;
    if (e.status === 429) return words.busy;
    if (e.status === 401 || e.status === 403) return words.denied;
  }
  return words.failed;
}
export function GoalForm({
  board,
  goal,
  commit,
  cancel,
  busy,
  mode,
}: { mode: 'create' | 'edit' | 'expand' | 'report' | 'assign' | 'reopen' } & FormProps) {
  const w = useT().goalWorkspace;
  const [version, setVersion] = useState(board.version);
  const edit = mode === 'edit';
  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = e.currentTarget;
    const fields = Object.fromEntries(new FormData(form));
    const data = mode === 'expand' ? { steps: [fields] } : fields;
    if (await commit({ action: mode, goal: goal?.id, ...data }, version)) {
      cancel?.();
    }
  }
  return (
    <form className="goal-form" onSubmit={(e) => void submit(e)}>
      {(mode === 'create' || edit || mode === 'expand') && (
        <>
          <label>
            {mode === 'expand' ? w.stepTitle : w.outcome}
            <textarea
              className="setup-field"
              name="title"
              rows={2}
              required
              maxLength={4000}
              defaultValue={edit ? goal?.title : ''}
              placeholder={mode === 'create' ? w.goalExample : undefined}
            />
          </label>
          <label>
            {mode === 'create' ? w.optionalCheck : w.check}
            <input
              className="setup-field"
              name="criterion"
              required={mode !== 'create'}
              maxLength={600}
              defaultValue={edit ? goal?.criterion : ''}
              placeholder={mode === 'create' ? w.checkExample : undefined}
            />
          </label>
        </>
      )}
      {mode === 'report' && (
        <label>
          {w.evidence}
          <textarea
            className="setup-field"
            name="result"
            rows={3}
            maxLength={4000}
            required
            placeholder={w.evidenceExample}
          />
        </label>
      )}
      {mode === 'reopen' && (
        <label>
          {w.feedback}
          <textarea className="setup-field" name="feedback" rows={2} maxLength={1200} required />
        </label>
      )}
      {mode === 'assign' && (
        <label>
          {w.assignee}
          <select name="assignee" className="setup-field" required>
            {board.agents?.map((a) => (
              <option key={a.id} value={a.id}>
                {a.name}
              </option>
            ))}
          </select>
        </label>
      )}
      {version !== board.version && (
        <p role="status">
          {w.conflict}{' '}
          <button type="button" onClick={() => setVersion(board.version)}>
            {w.latest}
          </button>
        </p>
      )}
      <div className="goal-actions">
        <button className="primary" type="submit" disabled={busy || version !== board.version}>
          {w.submit[mode]}
        </button>
        {cancel && (
          <button type="button" onClick={cancel} disabled={busy}>
            {w.cancel}
          </button>
        )}
      </div>
    </form>
  );
}

export function Planner({
  board,
  goal,
  commit,
  cancel,
  busy,
  providerNames,
}: { goal: Goal; cancel: () => void; providerNames: Record<string, string> } & FormProps) {
  const w = useT().goalWorkspace,
    { language } = useLanguage();
  const [proposal, setProposal] = useState<Proposal | null>(null),
    [working, work] = useState(false),
    [error, fail] = useState('');
  const [version] = useState(board.version),
    [provider, setProvider] = useState(board.providers?.[0]?.id || '');
  const [conversation, setConversation] = useState(''),
    [answer, setAnswer] = useState('');
  const [controller] = useState(() => new AbortController());
  useEffect(() => () => controller.abort(), [controller]);
  async function plan(e: FormEvent) {
    e.preventDefault();
    if (working) return;
    const clarification = proposal?.question
      ? [conversation, proposal.question, answer].filter(Boolean).join('\n')
      : conversation;
    work(true);
    fail('');
    try {
      const next = await propose({ goal: goal.id, version, language, provider, clarification }, controller.signal);
      if (!controller.signal.aborted) {
        setProposal(next.proposal);
        setConversation(clarification);
        setAnswer('');
      }
    } catch (e) {
      if (!controller.signal.aborted) fail(errorText(w, e));
    } finally {
      if (!controller.signal.aborted) work(false);
    }
  }
  async function apply() {
    if (!proposal) return;
    const change = proposal.steps
      ? { action: 'expand', steps: proposal.steps }
      : { action: 'edit', title: goal.title, criterion: proposal.criterion };
    if (await commit({ ...change, goal: goal.id }, version)) cancel();
  }
  const offered = proposal?.steps || proposal?.criterion;
  return (
    <section className="goal-planner" aria-label={w.planner}>
      <h3>{w.planner}</h3>
      {!offered && (
        <form className="goal-form" onSubmit={(e) => void plan(e)}>
          {(board.providers?.length || 0) > 1 && (
            <label>
              {w.model}
              <select
                className="setup-field"
                value={provider}
                disabled={working}
                onChange={(e) => setProvider(e.target.value)}
              >
                {board.providers?.map((p) => (
                  <option key={p.id} value={p.id}>
                    {providerNames[p.id] || p.name}
                  </option>
                ))}
              </select>
            </label>
          )}
          {proposal?.question ? (
            <label>
              {proposal.question}
              <textarea
                className="setup-field"
                required
                maxLength={1000}
                rows={2}
                value={answer}
                onChange={(e) => setAnswer(e.target.value)}
              />
            </label>
          ) : (
            <p>{w.planHelp}</p>
          )}
          <div className="goal-actions">
            <button className="primary" disabled={working} type="submit">
              {working ? w.reviewing : proposal?.question ? w.reply : w.generate}
            </button>
            <button type="button" onClick={cancel}>
              {w.cancel}
            </button>
          </div>
        </form>
      )}
      {proposal?.steps && (
        <ol className="goal-proposal">
          {proposal.steps.map((s) => (
            <li key={s.title}>
              <strong>{s.title}</strong>
              <p>{s.criterion}</p>
            </li>
          ))}
        </ol>
      )}
      {proposal?.criterion && <p>{proposal.criterion}</p>}
      {offered && (
        <div className="goal-actions">
          <button
            className="primary"
            disabled={busy}
            onClick={() => void apply()}
          >
            {w.apply}
          </button>
          <button onClick={cancel} disabled={busy}>
            {w.cancel}
          </button>
        </div>
      )}
      {error && <p role="alert">{error}</p>}
    </section>
  );
}
