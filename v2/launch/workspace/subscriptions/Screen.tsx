import { useLayoutEffect, useRef, useState, useEffect } from 'react';
import { createPortal } from 'react-dom';
import { useT } from '../../../../apps/web/src/i18n';
import { fetchWithDeadline } from '../request';
import AccountTable from './AccountTable';
import type { AccountRow } from './AccountTable';
import { assignAgent } from './assign';
import type { EndpointChoice } from './assign';
import { PlanPicker } from '../../../../apps/web/src/ui/PlanPicker';
import { Edge } from '../../../../apps/web/src/ui/Edge';
import ConnectionAccess from './ConnectionAccess';
import type { Audience, Department } from './ConnectionAccess';
import type { Employee } from './Employees';

const ownerAudience: Audience = {mode:'owner'};

export type ConnectionEditor = {
  mount(host: HTMLElement, labels: Record<string, string>, options: { manage: boolean; changed: (state: Catalog | null, failed: boolean, selectedId?: string | null, completed?: boolean) => void }): void;
  unmount(host: HTMLElement): void;
  edit(group: 'plan' | 'api', id?: string): void;
  remove(id: string, name: string): void;
  startDevice(): Promise<void>;
  startTerminal(): Promise<void>;
  canCancelAttempt(id: string): boolean;
  cancelAttempt(id: string): Promise<boolean>;
  accountRows(state: Catalog, assignments: Record<string, Agent[]> | null): Connection[];
  footer: HTMLElement;
};

type Agent = { id: string; name: string; department?: string; busy?: boolean; model?: string; effort?: string };
type Connection = { id: string; name: string; status: string; providerId: string; agents: Agent[] | null; limit?: { window: string; resetsAt?: number }; canAssign: boolean };
type Catalog = { providers: { id: string; name: string; providerId?: string; method?: string; custom?: boolean }[]; hostOS?: string; ready?: string[]; connected?: string[]; terminalLogin?: string[]; limits?: Record<string,{resetsAt?:number}> };
type Windows = Record<string, { used: number; resetsAt?: number }>;
type RateSnapshot = { windows?: Windows; blocked?: boolean; groups?: {name:string;windows:Windows;blocked?:boolean}[]; checkedAt?: number };
type Summary = { owner?: string; host?: string; machineOnline?: Record<string,boolean>; assignments?: Record<string, Agent[]>; audiences?: Record<string, Audience>; departments?: Department[]; rates?: Record<string, RateSnapshot>; lastRates?: Record<string, {at:number;recheckUntil?:number;snapshot:RateSnapshot}>; accounts?: Record<string, { owner?: string; machines?: string[]; tokens?: number; windows?: Windows }>; modelCatalogues?: Record<string,boolean>; endpointChoices?: Record<string,EndpointChoice>; signInRequired?: Record<string,boolean> };
type Props = { editor: ConnectionEditor; labels: Record<string, string> & { connectionStates?: Record<string, string> }; onAgent: (id: string) => void; describeAgent: (agent: Agent) => Employee };

export default function Subscriptions({ editor, labels, onAgent, describeAgent }: Props) {
  const t = useT();
  const hostRef = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<Catalog | null>(null);
  const [failed, setFailed] = useState(false);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [editing, setEditing] = useState<'plan' | 'api' | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [revision, setRevision] = useState(0);
  const [assigning, setAssigning] = useState('');
  const [assignError, setAssignError] = useState(false);
  const [cancelError, setCancelError] = useState(false);
  const [cancelPending, setCancelPending] = useState(false);
  const [renewingId, setRenewingId] = useState<string | null>(null);
  const [summaryRevision, setSummaryRevision] = useState(0);
  const [summaryFailed, setSummaryFailed] = useState(false);
  const [summaryLoading, setSummaryLoading] = useState(false);
  const [ratesPending, setRatesPending] = useState(false);
  const abortRef = useRef<AbortController | null>(null);

  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    setState(null);
    editor.mount(host, labels, {
      manage: true,
      changed: (s, f, id, completed) => {
        setState(s); setFailed(f); setSelectedId(id ?? null);
        if (completed && !f) {
          setEditing(null);
          setRenewingId(null);
          setSummaryRevision((r) => r + 1);
        }
      },
    });
    return () => editor.unmount(host);
  }, [editor, labels, revision]);

  useEffect(() => {
    const ctrl = new AbortController();
    setSummaryLoading(true);
    fetchWithDeadline('/api/team/connections', { signal: ctrl.signal })
      .then((r) => {
        if (!r.ok) throw new Error();
        return r.json() as Promise<Summary>;
      })
      .then((s) => {
        if (ctrl.signal.aborted) return;
        setSummary(s);
        setSummaryFailed(false);
      })
      .catch(() => {
        if (!ctrl.signal.aborted) {
          setSummary(null);
          setSummaryFailed(true);
        }
      })
      .finally(() => {
        if (!ctrl.signal.aborted) {
          setAssigning('');
          setSummaryLoading(false);
        }
      });
    return () => ctrl.abort();
  }, [editor, revision, summaryRevision]);

  useEffect(() => () => { abortRef.current?.abort(); }, []);

  const hasSummary = Boolean(summary);

  useEffect(() => {
    if (!hasSummary) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let current: AbortController | undefined;

    const stop = () => {
      if (timer !== undefined) { clearTimeout(timer); timer = undefined; }
      if (current) { current.abort(); current = undefined; }
    };

    const poll = async () => {
      stop();
      if (document.hidden) return;
      const ctrl = new AbortController();
      current = ctrl;
      let delay = 60000;
      try {
        const r = await fetchWithDeadline('/api/team/connections/rates', { signal: ctrl.signal });
        if (!r.ok) { setRatesPending(false); return; }
        const data = await r.json() as { rates?: Summary['rates']; lastRates?: Summary['lastRates']; pending?: boolean; modelCatalogues?: Summary['modelCatalogues']; signInRequired?: Summary['signInRequired'] };
        if (!ctrl.signal.aborted && data.rates) {
          setSummary(prev => prev ? { ...prev, rates: data.rates, lastRates: data.lastRates, modelCatalogues: data.modelCatalogues, signInRequired: data.signInRequired } : prev);
          setRatesPending(Boolean(data.pending));
        }
        if (data.pending) delay = 2500;
      } catch {
        if (!ctrl.signal.aborted) setRatesPending(false);
      } finally {
        if (!ctrl.signal.aborted) {
          timer = setTimeout(poll, delay);
        }
      }
    };

    const onVisibility = () => { void poll(); };

    onVisibility();
    document.addEventListener('visibilitychange', onVisibility);

    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
      stop();
    };
  }, [hasSummary, summaryRevision, revision]);

  const states = labels.connectionStates;
  const providerMap = new Map(state?.providers.map((p) => [p.id, p.name]) ?? []);

  const resolveAccess = (id: string): { audience: Audience; departments: Department[] } | null => {
    if (!summary?.audiences || !summary?.departments) return null;
    if (!state?.connected?.includes(id)) return null;
    const audience = summary.audiences[id] ?? ownerAudience;
    return { audience, departments: summary.departments };
  };

  const resolveServes = (id: string): string | null => {
    const resolved = resolveAccess(id);
    if (!resolved) return null;
    const { audience, departments } = resolved;
    if (audience.mode === 'owner') return labels.accessPrivate;
    if (audience.mode === 'company') return labels.accessCompany;
    const names = (audience.departments ?? []).map(
      (d) => departments.find((dep) => dep.id === d)?.name ?? labels.accessDepartments
    );
    return names.join(', ');
  };

  const rows: AccountRow[] = state
    ? editor.accountRows(state, summary?.assignments ?? null).map((c) => {
        const detail = summary?.accounts?.[c.id];
        const machines = detail?.machines ?? (summary?.host ? [summary.host] : []);
        const status = c.status;
        const orchestrator = c.agents?.some((a) => a.id === 'orchestrator') ?? false;
        const rates = summary?.rates?.[c.id];
        const last = summary?.lastRates?.[c.id];
        const past = !rates && (c.status === 'signedIn' || c.status === 'limited') ? last : undefined;
        const machineOnline = summary?.machineOnline;
        const anyReachable = machines.some((m) => machineOnline?.[m] ?? (m === summary?.host));
        const now = Date.now();
        const renew = Boolean(summary?.signInRequired?.[c.id]) && (status === 'signedIn' || status === 'limited');
        const rechecking = past?.recheckUntil != null && past.recheckUntil > now;
        const staleReading = past && (now - past.at) >= 10 * 60 * 1000 && !rechecking;
        const projectedStatus = renew ? 'renew' : staleReading && anyReachable ? 'unknown' : status;
        const online = !renew && projectedStatus !== 'unknown' && (status === 'ready' || ((status === 'signedIn' || status === 'limited') && (Boolean(rates?.windows && Object.keys(rates.windows).length) || Boolean(past))));
        const statusLabel = renew ? labels.usageSignIn : projectedStatus === 'unknown' ? labels.statusUnknown : status === 'signedIn' && !rates?.windows && !past && ratesPending ? labels.checking : states?.[status] ?? status;
        const lastChecked = past ? labels.lastChecked + ' ' + new Intl.DateTimeFormat(document.documentElement.lang, {dateStyle:'short',timeStyle:'short'}).format(new Date(past.at)) : undefined;
        return {
          id: c.id,
          name: labels[c.id] || c.name,
          providerId: c.providerId,
          providerName: labels[c.providerId] || providerMap.get(c.providerId) || c.name,
          endpoint: summary?.endpointChoices?.[c.id],
          owner: detail?.owner || summary?.owner || t.tables.owner,
          host: machines.join(' '),
          machines: machines,
          activeHost: summary?.host,
          localLabel: labels.local_model,
          status: projectedStatus,
          statusLabel,
          online,
          tokens: detail?.tokens,
          windows: rates?.windows ?? (past ? past.snapshot.windows : undefined) ?? detail?.windows,
          groups: rates?.groups ?? (past ? past.snapshot.groups : undefined),
          lastChecked,
          checkedAt: rates?.checkedAt ?? past?.at,
          checkedLabel: labels.quotaAge,
          agents: c.agents?.map(describeAgent) ?? null,
          orchestrator,
          limit: renew ? undefined : c.limit,
          canAssign: c.canAssign && Boolean(summary?.assignments) && !summaryFailed,
          assignmentReason: !renew && !c.canAssign && status === 'signedIn' ? labels.agentUnavailable : undefined,
          assignLabel: assigning === c.id
            ? labels.assigningModel
            : orchestrator
              ? labels.assignedOrchestrator
              : labels.useForOrchestrator,
          serves: resolveServes(c.id),
          removeLabel: labels.disconnect,
          manageLabel: ['connecting','failed','pending'].includes(c.status) ? labels.continueSignIn : c.providerId === 'custom_api' || c.providerId === 'local_model' || c.providerId === 'glm' ? labels.editEndpoint : labels.reconnectAccount,
          removable: ['signedIn','ready','pending','restore','unreadable','limited'].includes(c.status),
          noPlanQuota: labels.noPlanQuota,
          cancelSignIn: labels.cancelSignIn,
          keepAccount: labels.keepAccount,
          canCancel: c.status === 'connecting' && editor.canCancelAttempt(c.id),
          machineOnline: summary?.machineOnline,
          canInspectModels: Boolean(summary?.modelCatalogues?.[c.id]) && Boolean(state?.connected?.includes(c.id)) && c.status !== 'connecting',
        };
      })
    : [];

  const begin = (group: 'plan' | 'api', id?: string) => {
    const renew = group === 'plan' && id && summary?.signInRequired?.[id] ? id : null;
    setRenewingId(renew);
    const reveal = () => requestAnimationFrame(() => hostRef.current?.closest('.connection-editor')?.scrollIntoView({ block: renew ? 'center' : 'nearest' }));
    if (editing && id && id === selectedId && (!renew || renewingId === id || editor.canCancelAttempt(id))) {
      reveal();
      return;
    }
    setCancelError(false);
    editor.edit(group, id);
    setEditing(group);
    if (renew && state?.terminalLogin?.includes(state.providers.find(p => p.id === renew)?.providerId ?? renew)) void editor.startTerminal();
    reveal();
  };

  const cancelEdit = () => {
    if (editing) { editor.edit(editing); }
    setEditing(null);
    setRenewingId(null);
  };

  async function onCancelAttempt(id: string) {
    if (cancelPending) return;
    setCancelPending(true);
    setCancelError(false);
    try {
      const ok = await editor.cancelAttempt(id);
      if (ok && selectedId === id) {
        setEditing(null);
      } else if (!ok) {
        setCancelError(true);
      }
    } finally {
      setCancelPending(false);
    }
  }

  async function assign(id: string) {
    if (assigning || summaryFailed || !summary?.assignments || !rows.some((r) => r.id === id && r.canAssign && !r.orchestrator)) return;
    setAssigning(id);
    setAssignError(false);
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    try {
      const expectedProvider = Object.entries(summary.assignments).find(([, agents]) => agents.some(a => a.id === 'orchestrator'))?.[0] ?? '';
      await assignAgent('/api/agents/orchestrator', id, expectedProvider, ctrl.signal, summary?.endpointChoices?.[id]?.version);
    } catch {
      if (!ctrl.signal.aborted) {
        setAssignError(true);
      }
    } finally {
      if (!ctrl.signal.aborted) {
        setSummaryRevision((r) => r + 1);
      }
    }
  }

  const renderAccess = (id: string) => {
    const resolved = resolveAccess(id);
    if (!resolved) return null;
    return (
      <ConnectionAccess
        key={id}
        id={id}
        labels={labels}
        departments={resolved.departments}
        audience={resolved.audience}
        onSaved={() => setSummaryRevision((r) => r + 1)}
      />
    );
  };

  const showPicker = editing === 'plan' && !selectedId;
  const activeProvider = selectedId ? state?.providers.find((p) => p.id === selectedId) : null;
  const displayName = (p: { id: string; name: string; providerId?: string }) =>
    p.providerId ? (labels[p.providerId] || state?.providers.find(item => item.id === p.providerId)?.name || p.providerId) + ' · ' + p.name : (labels[p.id] || p.name);
  const activeName = activeProvider ? displayName(activeProvider) : '';
  const renewing = editing === 'plan' && !!selectedId && selectedId === renewingId;
  const resetAt = state?.limits?.[selectedId ?? '']?.resetsAt;
  const passed = resetAt != null && resetAt > 0 && resetAt * 1000 <= Date.now();

  return (
    <section id="company-sheet" className="subscriptions-page" aria-labelledby="connections-heading" aria-busy={summaryLoading}>
      <div className="people subs">
        <div className="people-head">
          <div>
            <h1 id="connections-heading" tabIndex={-1}>{t.subs.heading}</h1>
            <p className="muted">{t.subs.intro}</p>
          </div>
          <div className="head-actions">
            {editing !== 'plan' && <button className="btn" disabled={!state || failed} onClick={() => begin('plan')}>{t.subs.connect}</button>}
            {editing !== 'api' && <button className="btn ghost" disabled={!state || failed} onClick={() => begin('api')}>{t.subs.connectApi}</button>}
          </div>
        </div>
        {failed && (
          <div role="alert">
            <p>{labels.plansError}</p>
            <button className="btn" onClick={() => setRevision((r) => r + 1)}>{labels.retry}</button>
          </div>
        )}
        {assignError && (
          <div role="alert">
            <p>{labels.cannotAssign}</p>
          </div>
        )}
        {cancelError && (
          <div role="alert">
            <p>{labels.disconnectFailed}</p>
          </div>
        )}
        {summaryFailed && (
          <div role="alert">
            <p>{labels.assignmentDetailsError}</p>
            <button className="btn" onClick={() => setSummaryRevision((r) => r + 1)}>{t.common.retry}</button>
          </div>
        )}
        {!failed && !state && !summaryLoading && <p>{t.common.loading}</p>}
        {!summary && summaryLoading && <p className="busy" role="status">{t.common.loading}</p>}
        {showPicker && (
          <PlanPicker
            single
            intro={labels.pickPlanHint}
            skipLabel={t.common.cancel}
            onSkip={cancelEdit}
            onPick={(providers) => {
              if (providers.length === 0) return;
              const first = providers[0];
              editor.edit('plan', first);
              if (state?.connected?.includes(first)) return;
              if (state?.providers.find(p => p.id === first)?.method === 'device') {
                void editor.startDevice();
              } else if (state?.terminalLogin?.includes(first)) {
                void editor.startTerminal();
              }
            }}
            actionText={(providers) => {
              if (providers.length === 0) return t.subs.connect;
              if (state?.connected?.includes(providers[0])) return t.common.next;
              const method = state?.providers.find(p => p.id === providers[0])?.method;
              if (method === 'device') return labels.startLogin;
              if (state?.terminalLogin?.includes(providers[0])) return labels.openLogin;
              if (method === 'console') return t.subs.getCommand;
              return t.common.next;
            }}
          />
        )}
        <div className={'connection-editor' + (renewing ? ' is-renewing' : '')} hidden={!editing || showPicker}>
          <Edge className="panel form-card" cut={12}>
            <div className="form-head">
              <h2 className="form-title">{renewing ? labels.reconnectAccount + ' · ' + activeName : editing === 'api' ? t.subs.connectApi : t.subs.connect}</h2>
              <p className="muted">{renewing ? (passed ? labels.renewAfterReset : labels.renewUsage) : editing === 'api' ? labels.modelPanelHint : activeName}</p>
            </div>
            <div className="form-grid">
              <div ref={hostRef} />
            </div>
            {createPortal(
              <button className="btn ghost" type="button" onClick={cancelEdit}>{t.common.cancel}</button>,
              editor.footer)}
          </Edge>
        </div>
        {!failed && state && (summary || summaryFailed) && (
          <AccountTable checkAfterReset={labels.checkAfterReset} weeklyLimitLabel={labels.weeklyLimitLabel} rows={rows} onManage={(id) => {
            const conn = rows.find((r) => r.id === id);
            const group: 'plan' | 'api' = conn?.providerId === 'custom_api' || conn?.providerId === 'local_model' ? 'api' : 'plan';
            begin(group, id);
          }} onRemove={(id, name) => editor.remove(id, name)} onAssign={(id) => void assign(id)} assigning={Boolean(assigning)} renderAccess={renderAccess} onAgent={onAgent} onCancelAttempt={(id) => void onCancelAttempt(id)} />
        )}
      </div>
    </section>
  );
}
