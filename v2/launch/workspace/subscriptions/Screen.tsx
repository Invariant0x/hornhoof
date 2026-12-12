import { useLayoutEffect, useRef, useState, useEffect } from 'react';
import { useT } from '../../../../apps/web/src/i18n';
import { fetchWithDeadline } from '../request';
import AccountTable from './AccountTable';
import type { AccountRow } from './AccountTable';
import { assignOrchestrator } from './assign';

export type ConnectionEditor = {
  mount(host: HTMLElement, labels: Record<string, string>, options: { manage: boolean; changed: (state: Catalog | null, failed: boolean) => void }): void;
  unmount(host: HTMLElement): void;
  edit(group: 'plan' | 'api', id?: string): void;
  accountRows(state: Catalog, assignments: Record<string, Agent[]> | null): Connection[];
};

type Agent = { id: string; name: string };
type Connection = { id: string; name: string; status: string; providerId: string; agents: Agent[] | null; limit?: { window: string; resetsAt?: number }; canAssign: boolean };
type Catalog = { providers: { id: string; name: string }[]; hostOS?: string; ready?: string[] };
type Summary = { owner?: string; host?: string; assignments?: Record<string, Agent[]>; accounts?: Record<string, { owner?: string; machines?: string[]; tokens?: number; windows?: Record<string, { used: number; resetsAt?: number }> }> };
type Props = { editor: ConnectionEditor; labels: Record<string, string> & { connectionStates?: Record<string, string> } };

export default function Subscriptions({ editor, labels }: Props) {
  const t = useT();
  const hostRef = useRef<HTMLDivElement>(null);
  const [state, setState] = useState<Catalog | null>(null);
  const [failed, setFailed] = useState(false);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [editing, setEditing] = useState<'plan' | 'api' | null>(null);
  const [revision, setRevision] = useState(0);
  const [assigning, setAssigning] = useState('');
  const [assignError, setAssignError] = useState(false);
  const [summaryRevision, setSummaryRevision] = useState(0);
  const [summaryFailed, setSummaryFailed] = useState(false);
  const abortRef = useRef<AbortController | null>(null);

  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    editor.mount(host, labels, {
      manage: true,
      changed: (s, f) => { setState(s); setFailed(f); },
    });
    return () => editor.unmount(host);
  }, [editor, labels, revision]);

  useEffect(() => {
    const ctrl = new AbortController();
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
        }
      });
    return () => ctrl.abort();
  }, [editor, revision, summaryRevision]);

  useEffect(() => () => { abortRef.current?.abort(); }, []);

  const states = labels.connectionStates;
  const providerMap = new Map(state?.providers.map((p) => [p.id, p.name]) ?? []);

  const rows: AccountRow[] = state
    ? editor.accountRows(state, summary?.assignments ?? null).map((c) => {
        const detail = summary?.accounts?.[c.id];
        const machines = detail?.machines ?? (summary?.host ? [summary.host] : []);
        const status = c.status;
        const orchestrator = c.agents?.some((a) => a.id === 'orchestrator') ?? false;
        return {
          id: c.id,
          name: labels[c.id] || c.name,
          providerId: c.providerId,
          providerName: labels[c.providerId] || providerMap.get(c.providerId) || c.name,
          owner: detail?.owner || summary?.owner || t.tables.owner,
          host: machines.join(' '),
          machines: machines,
          status,
          statusLabel: states?.[status] ?? status,
          tokens: detail?.tokens,
          windows: detail?.windows,
          agents: c.agents?.map((a) => a.name) ?? null,
          orchestrator,
          limit: c.limit,
          canAssign: c.canAssign && Boolean(summary?.assignments) && !summaryFailed,
          assignLabel: assigning === c.id
            ? labels.assigningModel
            : orchestrator
              ? labels.assignedOrchestrator
              : labels.useForOrchestrator,
        };
      })
    : [];

  const begin = (group: 'plan' | 'api', id?: string) => {
    editor.edit(group, id);
    setEditing(group);
    requestAnimationFrame(() => hostRef.current?.scrollIntoView({ block: 'nearest' }));
  };

  const cancelEdit = () => {
    if (editing) editor.edit(editing);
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

  return (
    <section id="company-sheet" className="subscriptions-page" aria-labelledby="connections-heading">
      <div className="people subs">
        <div className="people-head">
          <div>
            <h1 id="connections-heading" tabIndex={-1}>{t.subs.heading}</h1>
            <p className="muted">{t.subs.intro}</p>
          </div>
          <div className="head-actions">
            <button className="btn" onClick={() => begin('plan')}>{t.subs.connect}</button>
            <button className="btn ghost" onClick={() => begin('api')}>{t.subs.connectApi}</button>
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
        {!failed && !state && <p>{t.common.loading}</p>}
        {!failed && state && rows.length === 0 && <p>{t.subs.empty}</p>}
        <div className="connection-editor" hidden={!editing}>
          <div ref={hostRef} />
          <button className="btn ghost" onClick={cancelEdit}>{t.common.cancel}</button>
        </div>
        {!failed && state && rows.length > 0 && (
          <AccountTable checkAfterReset={labels.checkAfterReset} rows={rows} onManage={(id) => {
            const conn = rows.find((r) => r.id === id);
            const group: 'plan' | 'api' = conn?.providerId === 'custom_api' || conn?.providerId === 'local_model' ? 'api' : 'plan';
            begin(group, id);
          }} onAssign={(id) => void assign(id)} assigning={Boolean(assigning)} />
        )}
      </div>
    </section>
  );
}
