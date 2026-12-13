import { useState, useEffect } from 'react';
import ModelQuota from './ModelQuota';
import { fetchWithDeadline } from '../request';
import { useT } from '../../../../apps/web/src/i18n';
import { Rows, type Row } from '../../../../apps/web/src/ui/CardBlocks';

type PlanModel = { id: string; name: string; efforts?: string[]; defaultEffort?: string };

const SHOW_SEARCH_THRESHOLD = 8;

function ModelList({ id }: { id: string }) {
  const t = useT();
  const [models, setModels] = useState<PlanModel[] | null>(null);
  const [state, setState] = useState<'loading' | 'ok' | 'error'>('loading');
  const [query, setQuery] = useState('');
  const [attempt, setAttempt] = useState(0);
  const [selectedId, setSelectedId] = useState<string | null>(null);

  useEffect(() => {
    const ac = new AbortController();
    fetchWithDeadline(`/api/team/connections/${encodeURIComponent(id)}/models`, { signal: ac.signal })
      .then(async r => {
        if (ac.signal.aborted) return;
        if (!r.ok) { setState('error'); return; }
        const json = await r.json();
        if (ac.signal.aborted) return;
        if (!Array.isArray(json.models) || json.models.length < 1 || json.models.length > 60) { setState('error'); return; }
        const valid = json.models.every((m: unknown) => {
          if (typeof m !== 'object' || m === null) return false;
          const o = m as Record<string, unknown>;
          if (typeof o.id !== 'string' || !o.id) return false;
          if (typeof o.name !== 'string' || !o.name) return false;
          if ('efforts' in o && o.efforts !== undefined && (!Array.isArray(o.efforts) || !o.efforts.every((e: unknown) => typeof e === 'string'))) return false;
          return true;
        });
        if (!valid) { setState('error'); return; }
        setModels(json.models as PlanModel[]);
        setState('ok');
      })
      .catch(() => { if (!ac.signal.aborted) setState('error'); });
    return () => ac.abort();
  }, [id, attempt]);

  function retry() {
    setModels(null);
    setQuery('');
    setSelectedId(null);
    setState('loading');
    setAttempt(a => a + 1);
  }

  const filtered = query
    ? models?.filter(m => m.name.toLowerCase().includes(query.toLowerCase()) || m.id.toLowerCase().includes(query.toLowerCase()))
    : models;

  const rows: Row[] = (filtered ?? []).map(m => {
    const label = <button type="button" className="model-option" aria-pressed={m.id === selectedId} onClick={() => setSelectedId(m.id === selectedId ? null : m.id)}><bdi title={m.id}>{m.name}</bdi></button>;
    if (m.id === selectedId) return [m.id, label, <ModelQuota key={m.id} id={id} model={m} />];
    if (m.efforts?.length) {
      const effortLabels = m.efforts.map(e => t.agent.efforts[e] ?? e).join(', ');
      return [m.id, label, effortLabels];
    }
    return [m.id, label, m.id];
  });

  return (
    <>
      {state === 'loading' && <div role="status">{t.common.loading}</div>}
      {state === 'error' && (
        <div role="alert">
          {t.common.somethingWrong}{' '}
          <button type="button" className="btn ghost" onClick={retry}>{t.common.retry}</button>
        </div>
      )}
      {state === 'ok' && (
        <>
          {(models?.length ?? 0) > SHOW_SEARCH_THRESHOLD && (
            <input
              type="search"
              aria-label={t.subs.findModel}
              placeholder={t.subs.findModel}
              value={query}
              onChange={e => { setQuery(e.target.value); setSelectedId(null); }}
            />
          )}
          {rows.length > 0 ? (
            <Rows rows={rows} />
          ) : (
            <p>{t.tables.noMatch}</p>
          )}
        </>
      )}
    </>
  );
}

export default function PlanModels({ id }: { id: string }) {
  const t = useT();
  const [open, setOpen] = useState(false);

  return (
    <details className="plan-models" onToggle={e => setOpen(e.currentTarget.open)}>
      <summary>{t.subs.apiModels}</summary>
      {open && <ModelList key={id} id={id} />}
    </details>
  );
}
