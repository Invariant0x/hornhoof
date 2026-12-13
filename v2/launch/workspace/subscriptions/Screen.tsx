import { useLayoutEffect, useRef, useState, useEffect } from 'react';
import { createPortal } from 'react-dom';
import { useT } from '../../../../apps/web/src/i18n';
import { fetchWithDeadline } from '../request';
import AccountTable from './AccountTable';
import type { AccountRow } from './AccountTable';
import { assignOrchestrator } from './assign';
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
  accountRows(state: Catalog, assignments: Record<string, Agent[]> | null): Connection[];
  footer: HTMLElement;
};

type Agent = { id: string; name: string; department?: string; busy?: boolean; model?: string; effort?: string };
type Connection = { id: string; name: string; status: string; providerId: string; agents: Agent[] | null; limit?: { window: string; resetsAt?: number }; canAssign: boolean };
type Catalog = { providers: { id: string; name: string; providerId?: string; method?: string; custom?: boolean }[]; hostOS?: string; ready?: string[]; connected?: string[]; terminalLogin?: string[] };
type Windows = Record<string, { used: number; resetsAt?: number }>;
type Summary = { owner?: string; host?: string; assignments?: Record<string, Agent[]>; audiences?: Record<string, Audience>; departments?: Department[]; rates?: Record<string, { windows?: Windows; blocked?: boolean; groups?: {name:string;windows:Windows;blocked?:boolean}[] }>; accounts?: Record<string, { owner?: string; machines?: string[]; tokens?: number; windows?: Windows }> };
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
  const [summaryRevision, setSummaryRevision] = useState(0);
  const [summaryFailed, setSummaryFailed] = useState(false);
  const [summaryLoading, setSummaryLoading] = useState(false);
  const abortRef = useRef<AbortController | null>(null);

  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    editor.mount(host, labels, {
      manage: true,
      changed: (s, f, id, completed) => {
        setState(s); setFailed(f); setSelectedId(id ?? null);
        if (completed && !f) {
          setEditing(null);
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
        if (!r.ok) return;
        const data = await r.json() as { rates?: Summary['rates']; pending?: boolean };
        if (!ctrl.signal.aborted && data.rates) {
          setSummary(prev => prev ? { ...prev, rates: data.rates } : prev);
        }
        if (data.pending) delay = 2500;
      } catch {
        // offline keeps previous rates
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
        const online = status === 'ready' || ((status === 'signedIn' || status === 'limited') && Boolean(rates?.windows && Object.keys(rates.windows).length));
        return {
          id: c.id,
          name: labels[c.id] || c.name,
          providerId: c.providerId,
          providerName: labels[c.providerId] || providerMap.get(c.providerId) || c.name,
          owner: detail?.owner || summary?.owner || t.tables.owner,
          host: machines.join(' '),
          machines: machines,
          activeHost: summary?.host,
          localLabel: labels.local_model,
          status,
          statusLabel: states?.[status] ?? status,
          online,
          tokens: detail?.tokens,
          windows: rates?.windows ?? detail?.windows,
          groups: rates?.groups,
          agents: c.agents?.map(describeAgent) ?? null,
          orchestrator,
          limit: c.limit,
          canAssign: c.canAssign && Boolean(summary?.assignments) && !summaryFailed,
          assignLabel: assigning === c.id
            ? labels.assigningModel
            : orchestrator
              ? labels.assignedOrchestrator
              : labels.useForOrchestrator,
          serves: resolveServes(c.id),
          removeLabel: labels.disconnect,
          manageLabel: c.providerId === 'custom_api' || c.providerId === 'local_model' || c.providerId === 'glm' ? labels.editEndpoint : labels.reconnectAccount,
          removable: ['signedIn','ready','pending','restore','unreadable','limited'].includes(c.status),
        };
      })
    : [];

  const begin = (group: 'plan' | 'api', id?: string) => {
    editor.edit(group, id);
    setEditing(group);
    requestAnimationFrame(() => hostRef.current?.scrollIntoView({ block: 'nearest' }));
  };

  const cancelEdit = () => {
    if (editing) { editor.edit(editing); }
    setEditing(null);
  };

  async function assign(id: string) {
    if (assigning || summaryFailed || !summary?.assignments || !rows.some((r) => r.id === id && r.canAssign && !r.orchestrator)) return;
    setAssigning(id);
    setAssignError(false);
    const ctrl = new AbortController();
    abortRef.current = ctrl;
    try {
      await assignOrchestrator(id, ctrl.signal);
      if (ctrl.signal.aborted) return;
      setSummaryRevision((r) => r + 1);
    } catch {
      if (!ctrl.signal.aborted) {
        setAssigning('');
        setAssignError(true);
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

  return (
    <section id="company-sheet" className="subscriptions-page" aria-labelledby="connections-heading" aria-busy={summaryLoading}>
      <div className="people subs">
        <div className="people-head">
          <div>
            <h1 id="connections-heading" tabIndex={-1}>{t.subs.heading}</h1>
            <p className="muted">{t.subs.intro}</p>
          </div>
          <div className="head-actions">
            {editing !== 'plan' && <button className="btn" onClick={() => begin('plan')}>{t.subs.connect}</button>}
            {editing !== 'api' && <button className="btn ghost" onClick={() => begin('api')}>{t.subs.connectApi}</button>}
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
        <div className="connection-editor" hidden={!editing || showPicker}>
          <Edge className="panel form-card" cut={12}>
            <div className="form-head">
              <h2 className="form-title">{editing === 'api' ? t.subs.connectApi : t.subs.connect}</h2>
              <p className="muted">{editing === 'api' ? labels.modelPanelHint : activeName}</p>
            </div>
            <div className="form-grid">
              <div ref={hostRef} />
            </div>
            {createPortal(
              <button className="btn ghost" type="button" onClick={cancelEdit}>{t.common.cancel}</button>,
              editor.footer)}
          </Edge>
        </div>
        {!failed && state && (
          <AccountTable checkAfterReset={labels.checkAfterReset} weeklyLimitLabel={labels.weeklyLimitLabel} rows={rows} onManage={(id) => {
            const conn = rows.find((r) => r.id === id);
            const group: 'plan' | 'api' = conn?.providerId === 'custom_api' || conn?.providerId === 'local_model' ? 'api' : 'plan';
            begin(group, id);
          }} onRemove={(id, name) => editor.remove(id, name)} onAssign={(id) => void assign(id)} assigning={Boolean(assigning)} renderAccess={renderAccess} onAgent={onAgent} />
        )}
      </div>
    </section>
  );
}
