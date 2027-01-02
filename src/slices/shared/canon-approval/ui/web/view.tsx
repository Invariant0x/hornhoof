import { useCallback, useEffect, useRef, useState } from "react";
import { Badge, Button, CutFrame, Field, Notice, Loading } from "#controls";
import { ApiError, say } from "#api";
import { fillTemplate, useCopy, useLocale } from "#locale";
import {
  approve,
  decline,
  fetchDiff,
  fetchOverview,
  type Candidate,
  type Diff,
  type Overview,
  type RuleChange,
} from "./client";
import { copy } from "./labels";
import { mayApprove, shown } from "./model";
import s from "./canon.module.css";

function Changes({ title, rows }: { title: string; rows: RuleChange[] }) {
  if (!rows.length) return null;
  return (
    <section>
      <h4>{title}</h4>
      <ul>
        {rows.map((row) => (
          <li key={row.rule}>
            <code>{row.rule}</code>
            {row.before !== undefined ? ` ${shown(row.before)} → ${shown(row.after)}` : ` ${shown(row.value)}`}
          </li>
        ))}
      </ul>
    </section>
  );
}

export type ScreenProps = {
  overview: Overview;
  diff?: Diff;
  typed: string;
  busy?: boolean;
  result?: string;
  resultError?: boolean;
  onPick: (id: string) => void;
  onType: (value: string) => void;
  onApprove: () => void;
  onDecline: () => void;
};

/** The screen itself, without any loading: the exact edition, what it changes, and the one way to confirm it. */
export function ApprovalScreen({ overview, diff, typed, busy = false, result, resultError = false, onPick, onType, onApprove, onDecline }: ScreenProps) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const { integrity, active, candidates } = overview;
  const added = diff?.rules.added ?? [];
  const removed = diff?.rules.removed ?? [];
  const changed = diff?.rules.changed ?? [];
  return (
    <div>
      {!integrity.ok && <Notice error>{fillTemplate(t.broken, { line: integrity.line, reason: say(integrity.reason, language) })}</Notice>}
      <p>
        {active ? (
          <>
            {t.activeNow}: <code>{active.release_id}</code>
          </>
        ) : (
          t.activeNone
        )}
      </p>
      <h3>{t.candidates}</h3>
      {candidates.length === 0 && <p>{t.noCandidates}</p>}
      <ul>
        {candidates.map((c: Candidate) => (
          <li key={c.release_id}>
            <Button onClick={() => onPick(c.release_id)} disabled={!c.verified}>
              {c.release_id}
            </Button>{" "}
            {c.approved && <Badge>{t.statusApproved}</Badge>}
            {!c.verified && <Badge>{t.statusUnverified}</Badge>}
          </li>
        ))}
      </ul>
      {!diff && <p>{t.pickOne}</p>}
      {diff && (
        <CutFrame as="section" className={s.card}>
          <h3>{t.edition}</h3>
          <dl>
            <dt>{t.version}</dt>
            <dd>{diff.version}</dd>
            <dt>{t.identifier}</dt>
            <dd>
              <code>{diff.release_id}</code>
            </dd>
            <dt>{t.hash}</dt>
            <dd>
              <code>{diff.sha256}</code>
            </dd>
            {diff.parent && (
              <>
                <dt>{t.parent}</dt>
                <dd>
                  <code>{diff.parent}</code>
                </dd>
              </>
            )}
          </dl>
          <h4>{t.changes}</h4>
          {!added.length && !removed.length && !changed.length && <p>{t.noChanges}</p>}
          <Changes title={t.added} rows={added} />
          <Changes title={t.removed} rows={removed} />
          <Changes title={t.changed} rows={changed} />
          <h4>{t.consequences}</h4>
          <p>{fillTemplate(t.becomesErrors, { rules: diff.becomes_errors.rules, removed: diff.becomes_errors.removed })}</p>
          <p>
            {t.projects}: {diff.projects.length ? diff.projects.join(", ") : t.projectsNone}
          </p>
          {diff.migration && (
            <p>
              {t.migration}: {diff.migration}
            </p>
          )}
          {diff.compat.length > 0 && (
            <p>
              {t.compat}: {diff.compat.join(", ")}
            </p>
          )}
          <Field
            label={t.typeToConfirm}
            value={typed}
            placeholder={t.typePlaceholder}
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => onType(event.target.value)}
            onPaste={(event) => event.preventDefault()}
          />
          <Button onClick={onApprove} disabled={!mayApprove(typed, diff, overview, busy)}>
            {t.approve}
          </Button>{" "}
          <Button onClick={onDecline} disabled={busy || !integrity.ok}>
            {t.decline}
          </Button>
        </CutFrame>
      )}
      {result && <Notice error={resultError}>{result}</Notice>}
    </div>
  );
}

export default function CanonApproval() {
  const t = useCopy(copy);
  const [overview, setOverview] = useState<Overview>();
  const [state, setState] = useState<"loading" | "ready" | "forbidden" | "error">("loading");
  const [diff, setDiff] = useState<Diff>();
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ text: string; error?: boolean }>();

  const load = useCallback(async (signal?: AbortSignal) => {
    setState("loading");
    try {
      setOverview(await fetchOverview(signal));
      setState("ready");
    } catch (error) {
      if (signal?.aborted) return;
      setState(error instanceof ApiError && error.status === 403 ? "forbidden" : "error");
    }
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  // Without an answer nobody refused: the decision may have been written.
  const failure = (error: unknown) => {
    const message = error instanceof Error ? error.message : "";
    return error instanceof ApiError ? fillTemplate(t.actionError, { message }) : message;
  };
  // An answer for a pick that a later pick or a decision overtook is dropped.
  const latest = useRef(0);
  const pick = async (id: string) => {
    const turn = ++latest.current;
    setTyped("");
    setResult(undefined);
    try {
      const next = await fetchDiff(id);
      if (turn === latest.current) setDiff(next);
    } catch (error) {
      if (turn !== latest.current) return;
      setDiff(undefined);
      setResult({ text: failure(error), error: true });
    }
  };
  const decide = async (act: (d: Diff) => Promise<{ already: boolean }>, done: string, again: string) => {
    if (!diff) return;
    latest.current++;
    setBusy(true);
    try {
      const { already } = await act(diff);
      setResult({ text: already ? again : done });
      setTyped("");
      setDiff(undefined);
      await load();
    } catch (error) {
      setResult({ text: failure(error), error: true });
      await load();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={s.panel}>
      <CutFrame as="section" className={s.card}>
        <h2>{t.heading}</h2>
        {state === "forbidden" && <Notice error>{t.forbidden}</Notice>}
        {((state === "loading" && !overview) || state === "error") && (
          <Loading text={t.loading} error={state === "error" && t.loadError} onRetry={() => void load()} />
        )}
        {(state === "ready" || state === "loading") && overview && (
          <ApprovalScreen
            overview={overview}
            diff={diff}
            typed={typed}
            busy={busy}
            result={result?.text}
            resultError={result?.error}
            onPick={(id) => void pick(id)}
            onType={setTyped}
            onApprove={() => void decide((d) => approve(d, typed), t.approved, t.alreadyApproved)}
            onDecline={() => void decide(decline, t.declined, t.alreadyDeclined)}
          />
        )}
      </CutFrame>
    </div>
  );
}
