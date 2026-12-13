import { useState, useEffect } from 'react';
import { fetchWithDeadline } from '../request';
import { useT, useLanguage } from '../../../../apps/web/src/i18n';
import { Blocks, Block, Rows, type Row } from '../../../../apps/web/src/ui/CardBlocks';
import { TokenReport, TokenCount } from '../../../../apps/web/src/ui/Tokens';
import type { TokenPeriods, ModelTokens } from '../../../../apps/web/src/types';

type Usage = {
  total: number;
  days: Record<string, number>;
  models: Record<string, number>;
  periods?: TokenPeriods;
};

function toModelTokens(models: Record<string, number>): ModelTokens[] {
  return Object.entries(models)
    .sort((a, b) => b[1] - a[1])
    .map(([m, total]) => ({ model: m || null, total }));
}

function buildDayRows(days: Record<string, number>, language: string): Row[] {
  const fmt = new Intl.DateTimeFormat(language, { timeZone: 'UTC', year: 'numeric', month: 'short', day: 'numeric' });
  return Object.entries(days)
    .sort((a, b) => b[0].localeCompare(a[0]))
    .map(([d, v]) => [d, fmt.format(new Date(d + 'T00:00:00Z')), <TokenCount count={v} />]);
}

export default function UsageDetails({ id }: { id: string }) {
  const t = useT();
  const { language } = useLanguage();
  const [data, setData] = useState<Usage | null>(null);
  const [state, setState] = useState<'loading' | 'ok' | 'empty' | 'error'>('loading');
  const [tick, setTick] = useState(0);

  useEffect(() => {
    const ac = new AbortController();
    setState('loading');
    fetchWithDeadline(`/api/team/connections/${encodeURIComponent(id)}/usage`, {
      signal: ac.signal,
      headers: { 'X-Hornhoof-Time-Zone': Intl.DateTimeFormat().resolvedOptions().timeZone },
    })
      .then(async r => {
        if (ac.signal.aborted) return;
        if (r.status === 204) { setState('empty'); return; }
        if (!r.ok) { setState('error'); return; }
        const json: Usage = await r.json();
        if (ac.signal.aborted) return;
        setData(json);
        setState('ok');
      })
      .catch(() => { if (!ac.signal.aborted) setState('error'); });
    return () => ac.abort();
  }, [id, tick]);

  if (state === 'loading') return <div role="status">{t.common.loading}</div>;
  if (state === 'empty') return (
    <Blocks>
      <Block title={t.subs.tokens.title} wide>
        <p>{t.subs.tokens.none}</p>
      </Block>
    </Blocks>
  );
  if (state === 'error') return <div role="alert">{t.common.somethingWrong} <button type="button" className="btn ghost" onClick={() => setTick(tick + 1)}>{t.common.retry}</button></div>;
  if (!data) return null;

  const dayRows = buildDayRows(data.days, language);

  if (data.periods) {
    return (
      <>
        <TokenReport tokens={data.periods} models={toModelTokens(data.models)} />
        {dayRows.length > 0 && (
          <details>
            <summary>{t.subs.tokensColumn} (UTC)</summary>
            <Rows rows={dayRows} />
          </details>
        )}
      </>
    );
  }

  return (
    <Blocks>
      <Block title={`${t.subs.tokensColumn} (UTC)`}>
        <Rows rows={[[`total`, t.subs.tokens.month, <TokenCount count={data.total} />]]} />
      </Block>
      <Block title={t.subs.tokens.byModel}>
        <Rows rows={toModelTokens(data.models).map(m => [m.model ?? '', m.model ?? t.subs.tokens.defaultModel, <TokenCount count={m.total} />])} />
      </Block>
    </Blocks>
  );
}
