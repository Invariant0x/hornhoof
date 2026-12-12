import { useState, useEffect } from 'react';
import { fetchWithDeadline } from '../request';
import { useT, useLanguage } from '../../../../apps/web/src/i18n';
import { Blocks, Block, Rows, Meter, type Row } from '../../../../apps/web/src/ui/CardBlocks';
import { TokenCount } from '../../../../apps/web/src/ui/Tokens';

type Usage = { total: number; days: Record<string, number>; models: Record<string, number> };

export default function UsageDetails({ id }: { id: string }) {
  const t = useT();
  const { language } = useLanguage();
  const [data, setData] = useState<Usage | null>(null);
  const [state, setState] = useState<'loading' | 'ok' | 'empty' | 'error'>('loading');
  const [tick, setTick] = useState(0);

  useEffect(() => {
    const ac = new AbortController();
    setState('loading');
    fetchWithDeadline(`/api/team/connections/${encodeURIComponent(id)}/usage`, { signal: ac.signal })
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
  if (state === 'empty') return <>{t.subs.noReading}</>;
  if (state === 'error') return <div role="alert">{t.common.somethingWrong} <button type="button" className="btn ghost" onClick={() => setTick(tick + 1)}>{t.common.retry}</button></div>;
  if (!data) return null;

  const fmt = new Intl.DateTimeFormat(language, { timeZone: 'UTC', year: 'numeric', month: 'short', day: 'numeric' });
  const share = new Intl.NumberFormat(language, { style: 'percent' });
  const dayRows: Row[] = Object.entries(data.days)
    .sort((a, b) => b[0].localeCompare(a[0]))
    .map(([d, v]) => [d, fmt.format(new Date(d + 'T00:00:00Z')), <TokenCount count={v} />]);
  const modelRows: Row[] = Object.entries(data.models)
    .sort((a, b) => b[1] - a[1])
    .map(([m, v]) => {
      const frac = data.total > 0 ? v / data.total : 0;
      return [m, m || t.subs.tokens.defaultModel, (
        <span className="cb-meter">
          <span className="tk-model"><TokenCount count={v} /><small>{share.format(frac)}</small></span>
          <Meter used={frac} />
        </span>
      )];
    });

  return (
    <Blocks>
      <Block title={`${t.subs.tokensColumn} (UTC)`}>
        <Rows rows={[[`total`, t.subs.tokens.month, <TokenCount count={data.total} />], ...dayRows]} />
      </Block>
      <Block title={t.subs.tokens.byModel}>
        <Rows rows={modelRows} />
      </Block>
    </Blocks>
  );
}
