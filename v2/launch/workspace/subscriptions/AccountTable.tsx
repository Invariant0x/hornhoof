import { useT } from '../../../../apps/web/src/i18n';
import { SortTable, type TableColumn } from '../../../../apps/web/src/ui/SortTable';
import { NameWithSign } from '../../../../apps/web/src/ui/Cards';
import { ProviderMark, PayIcon } from '../../../../apps/web/src/ui/icons';
import { TokenCount } from '../../../../apps/web/src/ui/Tokens';
import { Bar } from '../../../../apps/web/src/ui/Bar';
import { PLAN_PROVIDERS } from '../../../../apps/web/src/providers';
import { resetDurationAt, useNow } from '../../../../apps/web/src/ui/reset';
import { windowName } from '../../../../apps/web/src/ui/subscription';

export type AccountRow = {
  id: string;
  name: string;
  providerId: string;
  providerName: string;
  status: string;
  statusLabel: string;
  owner: string;
  host: string;
  machines: string[];
  agents: string[] | null;
  orchestrator: boolean;
  canAssign: boolean;
  assignLabel: string;
  limit?: { window: string; resetsAt?: number };
  windows?: Record<string, { used: number; resetsAt?: number }>;
  tokens?: number;
};

type Props = {
  rows: AccountRow[];
  onManage: (id: string) => void;
  onAssign: (id: string) => void;
  assigning: boolean;
};

function reading(r: AccountRow, window: string) {
  return r.windows?.[window] ?? (r.limit?.window === window ? {used: 1, resetsAt: r.limit.resetsAt} : undefined);
}

function limitColumn(t: ReturnType<typeof useT>, window: 'five_hour' | 'seven_day', now: number): TableColumn<AccountRow> {
  return {
    key: window,
    label: windowName(t, window),
    direction: -1,
    value: r => reading(r, window)?.used ?? null,
    className: 'k-opt',
    cell: r => {
      const w = reading(r, window);
      if (!w) return '\u2013';
      const used = w.used;
      const iso = w.resetsAt != null ? new Date(w.resetsAt * 1000).toISOString() : null;
      const duration = resetDurationAt(t, iso, now);
      return (
        <span className="cell-lim">
          <Bar used={used} />
          <span><b>{Math.round(used * 100)}%</b>{used >= 1 ? <span className="limit-held">{', ' + t.subs.limitReached(duration)}</span> : duration ? ', ' + t.subs.resetsIn(duration) : null}</span>
        </span>
      );
    },
  };
}

function buildColumns(t: ReturnType<typeof useT>, now: number): TableColumn<AccountRow>[] {
  return [
    {
      key: 'name',
      label: t.subs.columns.subscription,
      direction: 1,
      value: r => [r.name, r.owner],
      cell: r => (
        <span className="nmg">
          <ProviderMark provider={PLAN_PROVIDERS.find(id => id === r.providerId) ?? null} />
          <span className="nm">
            <span className="nm-l">
              <b>
                <NameWithSign
                  name={r.name}
                  sign={
                    r.providerId !== 'local_model' ? (
                      <span className="pay-sign">
                        <PayIcon kind={r.providerId === 'custom_api' ? 'api_key' : 'personal'} />
                      </span>
                    ) : undefined
                  }
                />
              </b>
            </span>
            {r.orchestrator && <small>{t.subs.orchestrator}</small>}
          </span>
        </span>
      ),
    },
    { key: 'owner', label: t.tables.owner, direction: 1, value: r => r.owner, cell: r => r.owner },
    {
      key: 'status',
      label: t.tables.status,
      direction: 1,
      value: r => r.status,
      className: 'k-status',
      cell: r => (
        <span className={`status ${r.status}`}>
          {r.status === 'ready' ? t.subs.states.ready : r.statusLabel}
        </span>
      ),
    },
    { key: 'serves', label: t.tables.serves, direction: 1, value: () => null, cell: () => '\u2013' },
    {
      key: 'machines',
      label: t.subs.columns.machine,
      direction: -1,
      value: r => r.host,
      cell: r =>
        r.machines.length > 0 ? (
          <ul className="where-list">
            {r.machines.map(host => (
              <li key={host} className="where-machine">
                <bdi>{host}</bdi>
              </li>
            ))}
          </ul>
        ) : (
          '\u2013'
        ),
    },
    limitColumn(t, 'five_hour', now),
    limitColumn(t, 'seven_day', now),
    {
      key: 'tokens',
      label: t.subs.tokensColumn,
      direction: -1,
      value: r => r.tokens ?? null,
      className: 'k-opt',
      cell: r => (r.tokens != null ? <TokenCount count={r.tokens} /> : '\u2013'),
    },
    {
      key: 'agents',
      label: t.tables.agents,
      direction: -1,
      value: r => (r.agents ? r.agents.length : null),
      cell: r => (r.agents != null ? String(r.agents.length) : '\u2013'),
    },
  ];
}

export default function AccountTable({ rows, onManage, onAssign, assigning }: Props) {
  const t = useT();
  const now = useNow();

  const columns = buildColumns(t, now);

  const search = {
    placeholder: t.tables.searchSubscriptions,
    short: t.tables.searchSubscriptionsShort,
    text: (r: AccountRow) => [r.name, r.host, r.providerName, r.owner, r.agents?.join(' ') ?? ''].join(' '),
    count: t.tables.subscriptionCount,
  };

  const filters = [
    {
      key: 'provider',
      label: t.tables.provider,
      values: (r: AccountRow) => [r.providerName],
      text: (s: string) => s,
      all: t.tables.all,
      mark: (s: string) => <ProviderMark provider={PLAN_PROVIDERS.find(id => id === rows.find(r => r.providerName === s)?.providerId) ?? null} />,
    },
    {
      key: 'owner',
      label: t.tables.owner,
      values: (r: AccountRow) => [r.owner],
      text: (s: string) => s,
      all: t.tables.all,
    },
  ];

  const card = (row: AccountRow) => (
    <div className="entry">
      <span className="entry-main">{row.agents?.join(', ') ?? ''}</span>
      <div className="entry-actions">
        <button type="button" className="btn ghost" disabled={assigning || !row.canAssign || row.orchestrator} onClick={() => onAssign(row.id)}>{row.assignLabel}</button>
        <button type="button" className="btn" onClick={() => onManage(row.id)}>{t.tables.settings}</button>
      </div>
    </div>
  );

  return (
    <SortTable
      rows={rows}
      columns={columns}
      name={r => r.name}
      initialSort={{ key: 'status', direction: 1 }}
      card={card}
      search={search}
      filters={filters}
    />
  );
}
