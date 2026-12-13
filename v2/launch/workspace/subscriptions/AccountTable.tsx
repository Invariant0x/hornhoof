import { useState, type ReactNode } from 'react';
import { choiceLabel, type EndpointChoice } from './assign';
import { modelGroup } from '@hornhoof/protocol';
import { ConfirmAction } from './ConfirmAction';
import { useT } from '../../../../apps/web/src/i18n';
import { SortTable, type TableColumn } from '../../../../apps/web/src/ui/SortTable';
import { CardFrame } from '../../../../apps/web/src/ui/Cards';
import { ProviderMark, MachineIcon, KeyIcon } from '../../../../apps/web/src/ui/icons';
import { TokenCount } from '../../../../apps/web/src/ui/Tokens';
import { Bar } from '../../../../apps/web/src/ui/Bar';
import { PLAN_PROVIDERS } from '../../../../apps/web/src/providers';
import { resetDurationAt, useNow } from '../../../../apps/web/src/ui/reset';
import { windowName } from '../../../../apps/web/src/ui/subscription';
import { Blocks, Block, Rows } from '../../../../apps/web/src/ui/CardBlocks';
import { CardTabs } from '../../../../apps/web/src/ui/CardTabs';
import { SectionGlyph } from '../../../../apps/web/src/ui/shell-glyphs';
import UsageDetails from './UsageDetails';
import Employees from './Employees';
import PlanModels from './PlanModels';

function ConnectionMark({provider}:{provider?:string}) {
  if (provider === 'custom_api') return <span className="pm connection-mark" aria-hidden="true"><KeyIcon /></span>;
  if (provider === 'local_model') return <span className="pm connection-mark" aria-hidden="true"><MachineIcon /></span>;
  return <ProviderMark provider={PLAN_PROVIDERS.find(id => id === provider) ?? null} />;
}

function isElapsed(w: { used: number; resetsAt?: number }, now: number): boolean {
  return w.used >= 1 && w.resetsAt != null && w.resetsAt > 0 && w.resetsAt * 1000 <= now;
}

export type RateGroup = {
  name: string;
  windows: Record<string, { used: number; resetsAt?: number }>;
  blocked?: boolean;
};

export type AccountRow = {
  id: string;
  name: string;
  providerId: string;
  providerName: string;
  status: string;
  statusLabel: string;
  online: boolean;
  owner: string;
  host: string;
  activeHost?: string;
  machines: string[];
  agents: { id: string; name: string; model?: string }[] | null;
  orchestrator: boolean;
  canAssign: boolean;
  assignLabel: string;
  assignmentReason?: string;
  limit?: { window: string; resetsAt?: number };
  windows?: Record<string, { used: number; resetsAt?: number }>;
  groups?: RateGroup[];
  tokens?: number;
  serves: string | null;
  localLabel: string;
  removeLabel: string;
  manageLabel: string;
  removable: boolean;
  noPlanQuota: string;
  cancelSignIn: string;
  keepAccount: string;
  canCancel: boolean;
  canInspectModels: boolean;
  lastChecked?: string;
  machineOnline?: Record<string,boolean>;
  checkedAt?: number;
  checkedLabel: string;
  endpoint?: EndpointChoice;
};

type Props = {
  rows: AccountRow[];
  onManage: (id: string) => void;
  onRemove: (id: string, name: string) => void;
  onAssign: (id: string) => void;
  onAgent: (id: string) => void;
  assigning: boolean;
  checkAfterReset: string;
  weeklyLimitLabel: string;
  renderAccess: (id: string) => ReactNode;
  onCancelAttempt: (id: string) => void;
};

function reading(r: AccountRow, window: string) {
  if (r.providerId === 'local_model') return undefined;
  if (r.groups?.length) return preferredGroup(r)?.windows[window];
  return r.windows?.[window] ?? (r.limit?.window === window ? {used: 1, resetsAt: r.limit.resetsAt} : undefined);
}

function preferredGroup(row: AccountRow): RateGroup | null {
  if (!row.groups || row.groups.length === 0) return null;
  const assignedModel = row.agents?.find(a => a.model)?.model;
  const matched = modelGroup(row.groups, assignedModel ?? null);
  if (matched) return matched;
  const open = row.groups.filter(g => !g.blocked);
  const gemini = modelGroup(open, 'gemini');
  if (gemini) return gemini;
  if (open.length > 0) return open[0];
  return row.groups[0];
}

function MachineList({ row }: { row: AccountRow }) {
  const t = useT();
  if (row.machines.length === 0) return <>{'\u2013'}</>;
  return (
    <ul className="where-list">
      {row.machines.map(host => {
        const online = row.machineOnline?.[host] ?? (host === row.activeHost ? true : undefined);
        return (
          <li key={host} className="where-machine">
            {online === false && <i className="dot offline" role="img" aria-label={t.subs.states.offline} title={t.subs.states.offline} />}
            {online === true && <i className="dot online" role="img" aria-label={t.machines.online} title={t.machines.online} />}
            <bdi>{host}</bdi>
          </li>
        );
      })}
    </ul>
  );
}

function limitColumn(t: ReturnType<typeof useT>, window: string, now: number, checkAfterReset: string): TableColumn<AccountRow> {
  return {
    key: window,
    label: windowName(t, window),
    direction: -1,
    value: r => {
      const w = reading(r, window);
      if (!w) return null;
      if (isElapsed(w, now)) return null;
      return w.used;
    },
    className: 'k-opt',
    cell: r => {
      const w = reading(r, window);
      if (!w) {
        if (window === 'seven_day' && (r.providerId === 'custom_api' || r.providerId === 'local_model')) {
          return (
            <span className="cell-lim">
              <span title={r.noPlanQuota} aria-label={r.noPlanQuota} style={{ fontSize: '1.4em' }}>∞</span>
            </span>
          );
        }
        return '\u2013';
      }
      const used = w.used;
      if (isElapsed(w, now)) {
        return <span className="muted">{checkAfterReset}</span>;
      }
      const iso = w.resetsAt != null && w.resetsAt > 0 ? new Date(w.resetsAt * 1000).toISOString() : null;
      const duration = resetDurationAt(t, iso, now);
      const group = preferredGroup(r);
      const days = r.checkedAt != null && r.checkedAt > 0 ? Math.floor((now - r.checkedAt) / 86400000) : 0;
      const caption = used >= 1 ? t.subs.limitReached(duration) : duration ? t.subs.resetsIn(duration) : '';
      const age = !duration && days >= 1 ? '(' + r.checkedLabel + ' ' + t.subs.ago.days(days) + ')' : '';
      const detail = [caption, age].filter(Boolean).join(' ');
      return (
        <span className="cell-lim" title={r.checkedAt != null ? new Date(r.checkedAt).toLocaleString(document.documentElement.lang, {dateStyle:'short',timeStyle:'short'}) : undefined}>
          <span className="quota-meter"><Bar used={used} /><b>{Math.round(used * 100)}%</b>{group && <bdi className="quota-group" title={group.name}>{group.name}</bdi>}</span>
          {detail && <span className="quota-details">{used >= 1 ? <span className="limit-held">{detail}</span> : detail}</span>}
        </span>
      );
    },
  };
}

function buildColumns(t: ReturnType<typeof useT>, now: number, checkAfterReset: string, weeklyLimitLabel: string): TableColumn<AccountRow>[] {
  return [
    {
      key: 'name',
      label: t.subs.columns.subscription,
      direction: 1,
      value: r => [r.name, r.owner],
      cell: r => (
        <span className="nmg">
          <ConnectionMark provider={r.providerId} />
          <span className="nm">
            <span className="nm-l">
              <b>{r.name}</b>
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
      value: r => r.online ? 'ready' : r.status,
      className: 'k-status',
      cell: r => (
        <span className={`status ${r.online ? 'ready' : r.status}`} title={r.lastChecked} tabIndex={r.lastChecked ? 0 : undefined} aria-description={r.lastChecked}>
          {r.online ? t.subs.states.ready : r.statusLabel}
        </span>
      ),
    },
    { key: 'serves', label: t.tables.serves, direction: 1, value: r => r.serves, cell: r => r.serves ?? '\u2013' },
    {
      key: 'machines',
      label: t.subs.columns.machine,
      direction: -1,
      value: r => r.host,
      cell: r => <MachineList row={r} />,
    },
    { ...limitColumn(t, 'seven_day', now, checkAfterReset), label: weeklyLimitLabel },
    {
      key: 'tokens',
      label: t.subs.tokensColumn,
      direction: -1,
      value: r => r.tokens ?? null,
      className: 'k-opt',
      cell: r => {
        const kindHint = r.providerId === 'local_model'
          ? r.localLabel
          : r.providerId === 'custom_api'
            ? t.subs.kindHint.api_key
            : t.subs.kindHint.personal;
        return (
          <span className="token-pair">
            <span className="token-kind" role="img" tabIndex={0} title={kindHint} aria-label={kindHint}>
              {r.providerId === 'local_model' ? <MachineIcon /> : r.providerId === 'custom_api' ? <KeyIcon /> : (
                <svg width="16" height="16" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <rect x="2" y="3" width="12" height="10" rx="1.5" stroke="currentColor" strokeWidth="1.2" />
                  <line x1="2" y1="7" x2="14" y2="7" stroke="currentColor" strokeWidth="1.2" />
                </svg>
              )}
            </span>
            {r.tokens != null ? <TokenCount count={r.tokens} /> : '\u2013'}
          </span>
        );
      },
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

type DetailTab = 'people' | 'usage' | 'machines' | 'settings';

function AccountDetails({ row, onManage, onRemove, onAssign, onAgent, assigning, now, checkAfterReset, renderAccess, onCancelAttempt }: Pick<Props,'onManage' | 'onRemove' | 'onAssign' | 'onAgent' | 'assigning' | 'checkAfterReset' | 'renderAccess' | 'onCancelAttempt'> & {row: AccountRow; now: number}) {
  const t = useT();
  const [open, setOpen] = useState<DetailTab>('people');
  const tabs: { key: DetailTab; name: string; count?: number }[] = [
    { key: 'people', name: t.cards.tabs.employees, count: row.agents?.length },
    { key: 'usage', name: t.cards.tabs.usage },
    { key: 'machines', name: t.cards.tabs.machines, count: row.machines.length },
    { key: 'settings', name: t.tables.settings },
  ];
  const reports = row.groups?.length
    ? row.groups.map(group => ({ label: group.name, source: { ...row, groups: undefined, limit: undefined, windows: group.windows } }))
    : [{ label: t.cards.tabs.usage, source: row }];
  const cancelAction = row.canCancel ? <ConfirmAction label={row.cancelSignIn} detail={row.name + ' · ' + row.keepAccount} disabled={false} onConfirm={() => onCancelAttempt(row.id)} /> : null;
  return (
    <CardFrame label={row.name} accent={row.orchestrator} head={null}>
      <CardTabs label={row.name} tabs={tabs} open={open} onOpen={setOpen} marked={t.cards.tabs.marked}>
        {open === 'people' && (
          <div className="employee-panel">
            <Employees agents={row.agents} onAgent={onAgent} />
            <div className="entry-actions">
              {cancelAction}
              {!row.canCancel && (row.status === 'pending' || row.status === 'failed' || row.status === 'renew') && (
                <button type="button" className="btn" onClick={() => onManage(row.id)}>{row.manageLabel}</button>
              )}
              {row.assignmentReason && <p className="muted">{row.assignmentReason}</p>}
              {row.status !== 'connecting' && row.status !== 'pending' && row.status !== 'failed' && row.status !== 'renew' && (
                <ConfirmAction key={row.endpoint?.version ?? row.id} label={row.assignLabel} detail={row.endpoint ? choiceLabel(row.name, row.endpoint) : row.name} disabled={assigning || !row.canAssign || row.orchestrator} onConfirm={() => onAssign(row.id)} />
              )}
            </div>
          </div>
        )}
        {open === 'usage' && (
          <>
            <UsageDetails id={row.id} />
            {row.providerId !== 'local_model' && (
              <Blocks>
                {reports.map(report => {
                  const keys = new Set<string>([
                    ...Object.keys(report.source.windows ?? {}),
                    ...(report.source.limit?.window ? [report.source.limit.window] : []),
                  ]);
                  const available = [...keys].filter(key => reading(report.source, key));
                  if (available.length === 0) return null;
                  return (
                    <Block key={report.label} title={report.label}>
                      <Rows rows={available.map(key => {
                        const col = limitColumn(t, key, now, checkAfterReset);
                        return [key, windowName(t, key), col.cell!(report.source)];
                      })} />
                    </Block>
                  );
                })}
              </Blocks>
            )}
          </>
        )}
        {open === 'machines' && (
          <Blocks>
            <Block title={t.cards.tabs.machines}>
              {row.machines.length > 0
                ? <MachineList row={row} />
                : t.subs.noMachine}
            </Block>
          </Blocks>
        )}
        {open === 'settings' && (
          <Blocks>
            <Block title={t.cards.account} actions={<div className="entry-actions">{cancelAction}<button type="button" className="btn" onClick={() => onManage(row.id)}>{row.manageLabel}</button>{row.removable && <button type="button" className="btn ghost danger" onClick={() => onRemove(row.id, row.name)}>{row.removeLabel}</button>}</div>}>
              <Rows rows={[[t.tables.provider, t.tables.provider, row.providerName], [t.tables.owner, t.tables.owner, row.owner], ...(row.endpoint ? [[t.agent.model, t.agent.model, <bdi>{row.endpoint.model}</bdi>] as [string, string, ReactNode]] : [])]} />
              {row.canInspectModels && <PlanModels key={row.id} id={row.id} />}
            </Block>
            {renderAccess(row.id)}
          </Blocks>
        )}
      </CardTabs>
    </CardFrame>
  );
}

export default function AccountTable({ rows, onManage, onRemove, onAssign, onAgent, assigning, checkAfterReset, weeklyLimitLabel, renderAccess, onCancelAttempt }: Props) {
  const t = useT();
  const now = useNow();

  const columns = buildColumns(t, now, checkAfterReset, weeklyLimitLabel);

  const search = {
    placeholder: t.tables.searchSubscriptions,
    short: t.tables.searchSubscriptionsShort,
    text: (r: AccountRow) => [r.name, r.host, r.providerName, r.owner, r.agents?.map(a => a.name).join(' ') ?? ''].join(' '),
    count: t.tables.subscriptionCount,
  };

  const filters = [
    {
      key: 'provider',
      label: t.tables.provider,
      values: (r: AccountRow) => [r.providerName],
      text: (s: string) => s,
      all: t.tables.all,
      mark: (s: string) => <ConnectionMark provider={rows.find(r => r.providerName === s)?.providerId} />,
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
    <AccountDetails key={row.id} row={row} onManage={onManage} onRemove={onRemove} onAssign={onAssign} onAgent={onAgent} assigning={assigning} now={now} checkAfterReset={checkAfterReset} renderAccess={renderAccess} onCancelAttempt={onCancelAttempt} />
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
      onSelect={id => {
        if (id != null) {
          const row = rows.find(r => r.id === id);
          if (row && (row.status === 'connecting' || row.status === 'failed' || row.status === 'pending')) {
            onManage(id);
          }
        }
      }}
      empty={<div className="empty-connections"><SectionGlyph section="subscriptions" egypt={false} /><span>{t.subs.empty}</span></div>}
    />
  );
}
