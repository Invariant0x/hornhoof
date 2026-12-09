import { RouteUnavailable, unavailableFailure } from './RouteUnavailable';
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode, type RefObject } from 'react';
import { api, ApiFailure, isAway } from '../api';
import { useStream } from '../live';
import { doneOf, useHeldRows, useLoad } from '../ui/Loading';
import { PlanConnection, ReadySaid } from '../ui/PlanConnection';
import { errorText, useLanguage, useT, type Language, type Messages } from '../i18n';
import { PROGRAM_NAMES, PROVIDER_NAMES, programName } from '../providers';
import type { JobView, Me, PlanFallback, ShownCommand, SubView } from '../types';
import { PlanFallbacks } from '../ui/PlanFallbacks';
import { Ask } from '../ui/Ask';
import { CommandBox, type ActiveCommand } from '../ui/CommandBox';
import { usePlanCommands } from './use-plan-commands';
import { commandForPlan, SubscriptionCommandBlocks, SubscriptionInstall } from './SubscriptionCommands';
import { ConnectPanel } from '../ui/ConnectPanel';
import { isKeyPlan, KeyForm } from '../ui/KeyForm';
import { useNow } from '../ui/reset';
import { SignInPanel } from '../ui/SignInPanel';
import { Block, Blocks, CardTop, EmptyBlock, Halves, Rows, type Row } from '../ui/CardBlocks';
import { CardFrame, NameWithSign } from '../ui/Cards';
import { CardTabs, type CardTab } from '../ui/CardTabs';
import { PayIcon, ProviderMark } from '../ui/icons';
import { AgentsCell, agentAmounts, RunningNow } from '../ui/RunningNow';
import { LimitCell, PlanHeadLimits } from '../ui/PlanLimits';
import { providerFilter, type FilterGroup } from '../ui/TableTools';
import { HeldTable, SortTable, type TableColumn } from '../ui/SortTable';
import type { TableSearch } from '../ui/TableTools';
import { ApiForm } from '../ui/ApiForm';
import { TokenCount, UsagePanel } from '../ui/Tokens';
import { Edge } from '../ui/Edge';
import { LoadFailure } from '../ui/LoadFailure';
import { shortName, stateOf, subName, TERMINAL_SIGNIN, windowName, windowUsage } from '../ui/subscription';
import { replaceSubscription } from './subscription-list';
import { sayIf } from '@hornhoof/protocol';
export { clock } from '../ui/subscription';

const POLL_MS = 1000;
const POLL_LIMIT_MS = 150_000;

type Test = { phase: 'running' } | { phase: 'done'; text: string } | { phase: 'failed'; text: string; tail: string | null };
/* A sign-in the owner runs now, in a terminal on one of the plan's machines. */
type Signing = { subId: string; nodeId: string; hostname: string };

const capital = (word: string) => word.charAt(0).toUpperCase() + word.slice(1);

/* Where a personal plan's sign-in works: on all of its owner's machines once signed in from Hornhoof (Codex on one of
   them at a time), else only on the machines it was signed in on by hand; nothing while none is signed in. */
function signinWords(t: Messages, language: Language, s: SubView): ReactNode {
  if (s.kind !== 'personal') return null;
  if (s.signedInOnce) {
    const leased = s.provider === 'codex' && s.leaseMachine ? t.subs.leaseOn(s.leaseMachine) : null;
    return <span className="cb-stack"><span>{t.subs.signInAll}</span>{leased && <span className="muted">{leased}</span>}</span>;
  }
  const ready = s.machines.filter(m => m.status === 'ready').map(m => m.hostname);
  return ready.length ? <span>{t.subs.signedInOn(new Intl.ListFormat(language, { type: 'conjunction' }).format(ready))}</span> : null;
}

/* The tier the plan's machines say they run on. A Claude plan signed in from Hornhoof holds a sign-in for a year that does
   not name its tier. */
function tierLine(t: Messages, s: SubView): string | null {
  if (s.kind !== 'personal' || s.accountsDiffer) return null;
  if (s.provider === 'codex' && s.tier) return s.tier === 'free' ? t.subs.codexFree : t.subs.tier('Codex', capital(s.tier));
  if (s.provider === 'claude') return s.tier ? t.subs.tier('Claude', capital(s.tier)) : s.signedInOnce ? t.subs.claudeYear : null;
  return null;
}

/* Two machines of the plan on different accounts or tiers. */
function differLine(t: Messages, s: SubView): string | null {
  const [first, ...rest] = s.accounts;
  if (!s.accountsDiffer || !first || !rest.length) return null;
  const other = rest.find(a => a.tier !== first.tier || (a.email ?? null) !== (first.email ?? null)) ?? rest[0]!;
  return t.subs.differentAccounts(first.hostname, other.hostname);
}

/* The address the plan's machines are signed in with, when the viewer may see it and all of them agree. */
function accountEmail(s: SubView): string | null {
  const emails = new Set(s.accounts.map(a => a.email ?? null));
  return !s.accountsDiffer && emails.size === 1 ? [...emails][0]! : null;
}

/* The shares of a plan's limits tasks may be given. */
const SHARES = [90, 80, 70, 60, 50];

const STATUS_ORDER = ['offline', 'not_connected', 'needs_login', 'needs_setup', 'waiting_machine', 'ready'];

/* A plan's state as this screen says it: an offline plan one of whose machines is on the line waits for its node there,
   and says so in words of its own (#2161). */
function planState(s: SubView) {
  const state = stateOf(s);
  return state === 'offline' && s.machines.some(m => m.hostOnline === true) ? 'not_connected' : state;
}

/* Its state, and under it the turns that wait for its sign-in meanwhile (#2436). */
function SubscriptionStatus({ sub }: { sub: SubView }) {
  const t = useT();
  const state = planState(sub);
  const words = <span className={`status ${state}`}>{t.subs.states[state]}</span>;
  if (!sub.signInWaits) return words;
  return <span className="cb-stack plan-waits">{words}<span className="muted">{t.subs.waits(sub.signInWaits)}</span></span>;
}

/* How the connection is paid, as a sign by its name; its words are its name and tooltip. */
function KindSign({ kind }: { kind: SubView['kind'] }) {
  const t = useT();
  return <span className="pay-sign" role="img" aria-label={t.subs.kindHint[kind]} title={t.subs.kindHint[kind]}><PayIcon kind={kind} /></span>;
}

/* The connection's short name with the sign of how it is paid, the orchestrator's role a small line under it. */
function SubscriptionName({ sub: s }: { sub: SubView }) {
  const t = useT();
  return <span className="nmg"><ProviderMark provider={s.provider} protocol={s.api?.protocol} /><span className="nm"><span className="nm-l"><b><NameWithSign name={shortName(t, s)} sign={<KindSign kind={s.kind} />} /></b></span>{s.isOrchestrator && <small>{t.subs.orchestrator}</small>}</span></span>;
}

/* What the connection's turns used in 30 days, or nothing from an older server. */
function TokensCell({ sub: s }: { sub: SubView }) {
  return s.tokens ? <span className="num"><TokenCount count={s.tokens.month.total} /></span> : null;
}

/* A limit's column name holds its number with its unit in one piece read left to right, between the marks that isolate it
   as a bdi dir="ltr" does on a page: a narrow table shows the name from an attribute, where no element can stand. */
const ltrPiece = (text: string) => `\u2066${text}\u2069`;

/* A limit's column. Its cell, as that of the tokens, may have nothing to say: an entry then leaves its name out too
   (k-opt, theme.css). An API has no plan limits: it says so once across both limit columns, under the name of both. */
function limitColumn(t: Messages, now: number, key: string): TableColumn<SubView> {
  const span = key === 'five_hour' ? (s: SubView) => (s.kind === 'api_key' ? { columns: 2, label: t.subs.limits } : null) : undefined;
  return { key, label: ltrPiece(windowName(t, key)), direction: -1, value: s => windowUsage(s, key, now), className: 'k-opt', cell: s => <LimitCell sub={s} name={key} now={now} />, span };
}

function subscriptionColumns(t: Messages, now: number): TableColumn<SubView>[] {
  return [
    { key: 'name', label: t.subs.columns.subscription, direction: 1, value: s => [shortName(t, s), s.owner.name], cell: s => <SubscriptionName sub={s} /> },
    { key: 'owner', label: t.tables.owner, direction: 1, value: s => s.owner.name, cell: s => s.owner.name },
    { key: 'status', label: t.tables.status, direction: 1, value: s => STATUS_ORDER.indexOf(planState(s)), className: 'k-status', cell: s => <SubscriptionStatus sub={s} /> },
    { key: 'serves', label: t.tables.serves, direction: 1, value: s => [s.place.kind === 'company' ? 0 : 1, s.place.name], cell: s => s.place.kind === 'company' ? t.people.wholeCompany : s.place.name },
    { key: 'machines', label: t.subs.columns.machine, direction: -1, value: s => s.kind === 'api_key' ? null : s.machines.length, cell: s => <MachinesCell sub={s} /> },
    ...['five_hour', 'seven_day'].map(key => limitColumn(t, now, key)),
    { key: 'tokens', label: t.subs.tokensColumn, direction: -1, value: s => s.tokens?.month.total ?? null, className: 'k-opt', cell: s => <TokensCell sub={s} /> },
    { key: 'agents', label: t.tables.agents, direction: -1, value: s => agentAmounts(s.agents ?? []), cell: s => <AgentsCell agents={s.agents ?? []} /> },
  ];
}

function MachinesCell({ sub: s }: { sub: SubView }) {
  const t = useT();
  if (s.kind === 'api_key') return <>{t.subs.builtin}</>;
  if (!s.machines.length) return <span className="muted">{t.subs.noMachine}</span>;
  /* Only each machine's name with a dot for whether it is online; the plan's own state is in its status column. */
  return <ul className="where-list" aria-label={t.subs.machinesOf(subName(t, s))}>{s.machines.map(m => {
    const online = m.hostOnline ?? m.online;
    const said = online ? t.machines.online : t.machines.noConnection;
    return <li key={m.id} className="where-machine"><i className={`dot ${online ? 'online' : 'offline'}`} role="img" aria-label={said} title={said} /><bdi>{m.hostname}</bdi></li>;
  })}</ul>;
}

function hostContactLine(t: Messages, language: Language, machines: SubView['machines']): string {
  const connected = machines.find(m => m.hostOnline);
  if (connected) return t.cards.notes.hostConnected(connected.hostname);
  const host = machines.length === 1 ? machines[0] : undefined;
  if (host?.hostLastSeenAt) {
    const at = new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(host.hostLastSeenAt));
    return t.cards.notes.hostLastContact(host.hostname, at);
  }
  if (host?.hostOnline === false) return t.cards.notes.hostContactUnknown(host.hostname);
  return t.cards.notes.offline(host?.hostname ?? '');
}

/* What keeps a plan that is not ready from working, and where: it waits for its machine, for the first setup of its
   program, or for its sign-in on a machine that is online, or on one that is not. */
function fixWords(t: Messages, s: SubView): string {
  if (s.status === 'waiting_machine') return t.cards.notes.waiting(s.owner.name);
  if (s.status === 'needs_setup') return setupWords(t, s);
  const online = s.machines.find(m => m.online);
  const host = s.machines.find(m => m.hostOnline) ?? s.machines[0];
  return online ? t.cards.notes.login(online.hostname, s.owner.name) : t.cards.notes.loginOffline(host?.hostname ?? '');
}

/* A plan signed in on its machine whose program asks its owner there to accept its terms, which nobody else may do. */
function setupWords(t: Messages, s: SubView): string {
  const waiting = s.machines.filter(m => m.status === 'needs_setup');
  const there = waiting.find(m => m.online) ?? waiting.find(m => m.hostOnline) ?? waiting[0];
  if (!there?.online) return t.cards.notes.setupOffline(there?.hostname ?? '');
  return t.cards.notes.setup(there.hostname, s.owner.name, PROGRAM_NAMES[s.provider]);
}

function subscriptionFilters(t: Messages, subs: SubView[]): FilterGroup<SubView>[] {
  const labels: Record<string, string> = t.subs.states;
  const groups: FilterGroup<SubView>[] = [
    { key: 'pay', label: t.subs.payFilter, values: s => [s.kind], text: kind => t.subs.pay[kind as SubView['kind']] ?? kind, mark: kind => <PayIcon kind={kind as SubView['kind']} /> },
    providerFilter(t.tables.provider, s => [s.provider]),
    { key: 'owner', label: t.tables.owner, values: s => [s.owner.id], text: id => subs.find(s => s.owner.id === id)?.owner.name ?? id },
    { key: 'status', label: t.tables.status, values: s => [planState(s)], text: value => labels[value] ?? value },
  ];
  /* Each group starts with All, as the Type one does. */
  return groups.map(group => ({ ...group, all: t.tables.all }));
}

/* The search of the plans' table: its hint, its short hint on a phone, the words of a plan it searches, and its count. */
const plansSearch = (t: Messages, language: Language): TableSearch<SubView> => ({
  placeholder: t.tables.searchSubscriptions, short: t.tables.searchSubscriptionsShort, text: s => subscriptionSearch(t, language, s), count: t.tables.subscriptionCount,
});

/* How many plan rows the table holds while they come: as many as it showed last in this tab, else three. */
const HELD_PLANS = 3;
const useHeldPlans = (plans: SubView[] | null): number => useHeldRows('plans', plans ? plans.length : null) ?? HELD_PLANS;

function subscriptionSearch(t: Messages, language: Language, s: SubView): string {
  return [subName(t, s), s.last4, programName(s), s.owner.name, s.place.kind === 'company' ? t.people.wholeCompany : s.place.name, s.tier, ...s.accounts.map(a => a.email), ...s.machines.map(m => m.hostname), ...(s.agents ?? []).flatMap(a => [a.name, sayIf(a.title, language)])].join(' ');
}

function finished(t: Messages, language: Language, sub: SubView, job: JobView): Test {
  if (job.status === 'done') {
    const ms = Date.parse(job.finishedAt ?? job.createdAt) - Date.parse(job.startedAt ?? job.createdAt);
    const seconds = new Intl.NumberFormat(language, { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(Math.max(0, ms) / 1000);
    return { phase: 'done', text: t.subs.answered((job.result ?? '').trim().slice(0, 80), seconds, job.machine) };
  }
  const errors = t.subs.testErrors;
  const text =
    job.error === 'not_logged_in' && sub.kind === 'api_key'
      ? errors.key_refused
      : (errors[job.error as keyof typeof errors] ?? errors.other);
  return { phase: 'failed', text, tail: job.error === 'agent_failed' && job.tail ? job.tail : null };
}

function TestResult({ test }: { test: Test }) {
  const t = useT();
  if (test.phase === 'running') return <p className="muted" role="status">{t.subs.testing}</p>;
  if (test.phase === 'done') return <p className="test ok" role="status">{test.text}</p>;
  return (
    <div className="test failed" role="status">
      <p>{test.text}</p>
      {test.tail && (
        <details>
          <summary>{t.subs.showOutput}</summary>
          <pre>{test.tail}</pre>
        </details>
      )}
    </div>
  );
}

type PlanControls = {
  command: ShownCommand | null | undefined;
  test: Test | undefined;
  asking: boolean;
  signing: Signing | null;
  note: SignNote | null;
  keying: boolean;
  setBudget: (sub: SubView, budget: number | null) => unknown;
  setTurnLimit: (sub: SubView, limit: number) => Promise<boolean>;
  setFallbacks: (sub: SubView, fallbacks: PlanFallback[]) => unknown;
  /* Every plan of the company this person sees, which a plan's fallbacks are named from. */
  plans: SubView[];
  runTest: (sub: SubView) => unknown;
  makeOrchestrator: (sub: SubView) => unknown;
  signIn: (sub: SubView, fresh: boolean) => unknown;
  setKeyFor: (id: string | null) => void;
  editing: boolean;
  setEditFor: (id: string | null) => void;
  saved: (sub: SubView) => void;
  /* Where an API connection may go: anywhere (null), or only the departments this person runs. */
  places: string[] | null;
  newCommand: (sub: SubView) => unknown;
  setConfirm: (id: string | null) => void;
  remove: (sub: SubView) => unknown;
  endSignIn: (signing: Signing, error: string | null) => void;
  stopSignIn: (signing: Signing) => unknown;
  /* The tab its card shows, and the way to show another. */
  tab: PlanTab | undefined;
  openTab: (id: string, tab: PlanTab) => void;
  /* A plan's connection after its sign-in code that failed or takes too long: try it again, or stop it. */
  retryConnection: (sub: SubView) => unknown;
  cancelConnection: (sub: SubView) => unknown;
  done: () => void;
};

type PlanProps = { sub: SubView; me: Me; controls: PlanControls };

/* The turn limit's field with Save beside it, and what is wrong with it under both. */
function PlanTurnLimit({ id, value, save }: { id: string; value: number; save(limit: number): Promise<boolean> }) {
  const t = useT();
  const field = useRef<HTMLInputElement>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  const [saving, setSaving] = useState(false);
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving) return;
    const limit = Number(draft ?? value);
    if (!Number.isInteger(limit) || limit < 1 || limit > 5) {
      setInvalid(true);
      field.current?.focus();
      return;
    }
    setSaving(true);
    try {
      if (await save(limit)) setDraft(null);
    } finally {
      setSaving(false);
    }
  }
  return (
    <form className="field plan-limit" noValidate onSubmit={event => void submit(event)} aria-busy={saving}>
      <input id={id} ref={field} type="number" min={1} max={5} step={1} value={draft ?? String(value)} disabled={saving}
        aria-describedby={invalid ? `${id}-note` : undefined} aria-invalid={invalid || undefined}
        onChange={event => { setDraft(event.target.value); setInvalid(false); }} />
      <button type="submit" className="act" disabled={saving || draft === null}>{saving ? t.common.saving : t.common.save}</button>
      {invalid && <span id={`${id}-note`} className="bad" dir="auto">{t.subs.turnLimitProblem}</span>}
    </form>
  );
}

/* Company scope changes an API connection's name, models and place, and so does a person who runs the department it serves. */
const changesApi = (s: SubView, me: Me) => s.kind === 'api_key' && (me.person.scopeKind === 'company' || s.canChange === true);

/* Who may set what a plan's tasks may use and which plans take them over: its owner and company scope. */
const owns = (s: SubView, me: Me) => s.owner.id === me.person.id || me.person.scopeKind === 'company';

/* How much of a personal plan's usage budget tasks may spend. */
function shareRow(t: Messages, id: string, { sub: s, me, controls }: PlanProps): Row {
  if (!owns(s, me)) return ['share', t.subs.share, s.budget === null ? t.subs.shareAll : `${s.budget}%`];
  return ['share', <label htmlFor={id}>{t.subs.share}</label>, (
    <span className="cb-select">
      <select id={id} aria-label={t.subs.shareLabel(subName(t, s))} value={s.budget === null ? '' : String(s.budget)} onChange={e => controls.setBudget(s, e.target.value ? Number(e.target.value) : null)}>
        <option value="">{t.subs.shareAll}</option>
        {SHARES.map(n => <option key={n} value={String(n)}>{`${n}%`}</option>)}
      </select>
    </span>
  )];
}

/* How many turns the plan runs at once on each machine. */
function turnsRow(t: Messages, id: string, { sub: s, me, controls }: PlanProps): Row {
  if (!owns(s, me) && !changesApi(s, me)) return ['turns', t.subs.turnLimit, s.turnLimit ?? 4];
  return ['turns', <label htmlFor={id}>{t.subs.turnLimit}</label>, <PlanTurnLimit key={s.id} id={id} value={s.turnLimit ?? 4} save={limit => controls.setTurnLimit(s, limit)} />];
}

/* The Tasks block: what tasks may spend of a personal plan that works beside how many turns it runs, on one line where
   both fit; a plan that does not work sets its turns alone. */
function TasksBlock(props: PlanProps) {
  const t = useT();
  const share = useId();
  const turns = useId();
  const limit = turnsRow(t, turns, props);
  return (
    <Block wide title={t.shell.tabs.tasks}>
      {props.sub.kind === 'personal' && works(props.sub, props.controls.note)
        ? <Halves><Rows rows={[shareRow(t, share, props)]} /><Rows rows={[limit]} /></Halves>
        : <Rows rows={[limit]} />}
    </Block>
  );
}

/* One action of a plan: its words, its name that says which plan, and whether it is busy now, as a test that runs. */
type Action = { key: string; text: string; label: string; run: () => unknown; busy?: boolean };

/* A test of a plan that works, while one of its machines is on the line. */
function testAction(t: Messages, { sub: s, controls: c }: PlanProps): Action | null {
  return s.online && works(s, c.note) ? { key: 'test', text: t.subs.runTest, label: t.subs.runTestLabel(subName(t, s)), run: () => c.runTest(s), busy: c.test?.phase === 'running' } : null;
}

function signInAction(t: Messages, { sub: s, me, controls: c }: PlanProps): Action | null {
  if (s.owner.id !== me.person.id || s.kind !== 'personal' || c.signing || !s.machines.some(m => m.online) || !TERMINAL_SIGNIN.has(s.provider)) return null;
  const again = s.signedInOnce && s.status === 'ready';
  const name = subName(t, s);
  return { key: 'signin', text: again ? t.subs.signInAgain : t.subs.signIn, label: again ? t.subs.signInAgainLabel(name) : t.subs.signInLabel(name), run: () => c.signIn(s, again) };
}

function keyAction(t: Messages, { sub: s, me, controls: c }: PlanProps): Action | null {
  if (s.owner.id !== me.person.id || s.kind !== 'personal' || !isKeyPlan(s.provider) || !s.machines.length || c.keying) return null;
  return { key: 'key', text: t.subs.pasteKey, label: t.subs.pasteKeyLabel(subName(t, s)), run: () => c.setKeyFor(s.id) };
}

function editAction(t: Messages, { sub: s, me, controls: c }: PlanProps): Action | null {
  if (!changesApi(s, me) || c.editing || !works(s, c.note)) return null;
  return { key: 'edit', text: t.subs.editApi, label: t.subs.editApiLabel(subName(t, s)), run: () => c.setEditFor(s.id) };
}

const those = (...actions: (Action | null)[]): Action[] => actions.filter((a): a is Action => a !== null);

/* A busy action keeps its focus and its place, and does nothing until it is done. */
function ActionButton({ action: a, className }: { action: Action; className: string }) {
  return <button className={className} type="button" aria-label={a.label} aria-disabled={a.busy || undefined} onClick={() => { if (!a.busy) a.run(); }}>{a.text}</button>;
}

const removable = (s: SubView, me: Me) => owns(s, me) || changesApi(s, me);

/* The question Remove asks, with the focus on its Cancel; once it is called off, the focus goes back to Remove. */
function useRemoveQuestion(asking: boolean) {
  const button = useRef<HTMLButtonElement>(null);
  const question = useRef<HTMLDivElement>(null);
  const asked = useRef(false);
  useEffect(() => {
    if (asking) question.current?.querySelector<HTMLButtonElement>('button.ghost')?.focus();
    else if (asked.current) button.current?.focus();
    asked.current = asking;
  }, [asking]);
  return { button, question };
}

/* The Orchestrator's row of a plan it does not run on, with the button that gives a ready plan to it. */
function orchestratorRow(t: Messages, { sub: s, me, controls: c }: PlanProps): Row | null {
  if (s.isOrchestrator) return null;
  const may = me.person.scopeKind === 'company' && s.place.kind === 'company' && works(s, c.note);
  return ['orchestrator', t.subs.orchestrator, <>
    <span>{t.subs.orchestratorNotUsed}</span>
    {may && <button className="act cb-end" type="button" aria-label={t.subs.useForOrchestratorLabel(subName(t, s))} onClick={() => c.makeOrchestrator(s)}>{t.subs.useForOrchestrator}</button>}
  </>];
}

/* The account a personal plan is signed in with, its tier and address where known, and that its machines differ; for an
   API connection, the end of its key. */
function accountRow(t: Messages, s: SubView): Row {
  if (s.kind === 'api_key') return ['account', t.cards.key, t.cards.keyEnds(s.last4 ?? '')];
  const tier = tierLine(t, s);
  const email = accountEmail(s);
  const differ = differLine(t, s);
  return ['account', t.cards.account, <>
    {tier && <span>{tier}</span>}{email && <span className="muted">{email}</span>}{differ && <span className="signin-line warn">{differ}</span>}
    {!tier && !email && !differ && <span>{PROVIDER_NAMES[s.provider]}</span>}
  </>];
}

/* Where the plan is signed in, with the ways to sign it in again while it works; the block above the employees offers
   them while it does not. */
function signInRow(t: Messages, language: Language, props: PlanProps): Row | null {
  /* A plan that waits for its sign-in says where only once it has one. */
  const words = props.sub.status === 'ready' ? signinWords(t, language, props.sub) : null;
  const actions = broken(props.sub) ? [] : those(signInAction(t, props), keyAction(t, props));
  if (!words && !actions.length) return null;
  return ['signin', t.subs.signInRow, <>
    {words}
    {actions.length > 0 && <span className="cb-end cb-acts">{actions.map(a => <ActionButton key={a.key} action={a} className="act" />)}</span>}
  </>];
}

/* The buttons of the Account block's title: the plan's test, an API connection's edit, and removal; none where this
   person may do none of them. */
function accountActions(t: Messages, props: PlanProps, removeButton: RefObject<HTMLButtonElement | null>): ReactNode {
  const { sub: s, me, controls: c } = props;
  const test = testAction(t, props);
  const edit = editAction(t, props);
  const remove = removable(s, me);
  if (!test && !edit && !remove) return undefined;
  return <>
    {test && <ActionButton action={test} className="btn" />}
    {edit && <ActionButton action={edit} className="act" />}
    {remove && <button ref={removeButton} className="act danger" type="button" aria-label={t.subs.removeLabel(subName(t, s))} onClick={() => c.setConfirm(s.id)}>{t.subs.remove}</button>}
  </>;
}

/* The Account block: whose the plan is and how it is signed in, with its test, edit and removal in the title. What a test
   or a sign-in pressed here says, and the question before a removal, stand under the rows. */
function AccountBlock(props: PlanProps) {
  const t = useT();
  const { language } = useLanguage();
  const { sub: s, controls: c } = props;
  const { button, question } = useRemoveQuestion(c.asking);
  return (
    <Block title={t.cards.account} actions={accountActions(t, props, button)}>
      <Rows rows={[
        ['owner', t.tables.owner, s.owner.name],
        accountRow(t, s),
        signInRow(t, language, props),
        ['serves', t.tables.serves, s.place.kind === 'company' ? t.subs.servesCompany : s.place.name],
        orchestratorRow(t, props),
      ]} />
      {c.test && <TestResult test={c.test} />}
      {!broken(s) && <SignInNote note={c.note} />}
      {c.asking && <div ref={question}><RemoveAsk sub={s} controls={c} /></div>}
    </Block>
  );
}

/* Its sign-in window when open, which shows the plan's connection after the code; else the connection on the card. The
   plan's status for the moment it is ready stays through both. */
function PlanExtra({ sub: s, controls: c, now }: Omit<PlanProps, 'me'> & { now: number }) {
  const on = c.signing;
  const connection = s.connecting ? <PlanConnection sub={s} connecting={s.connecting} now={now} onRetry={() => c.retryConnection(s)} onCancel={() => c.cancelConnection(s)} /> : null;
  return <>
    <ReadySaid sub={s} />
    {on && <SignInPanel subId={s.id} program={PROGRAM_NAMES[s.provider]} nodeId={on.nodeId} hostname={on.hostname} onEnd={error => c.endSignIn(on, error)} onStop={() => c.stopSignIn(on)} connection={connection} />}
    {!on && connection}
    {c.keying && isKeyPlan(s.provider) && <KeyForm sub={{ ...s, provider: s.provider }} onDone={c.done} onCancel={() => c.setKeyFor(null)} />}
    {c.editing && s.kind === 'api_key' && <ApiForm sub={s} places={c.places} onSaved={c.saved} onCancel={() => c.setEditFor(null)} />}
  </>;
}

/* command: the one that updates the nodes on the machines the text names. */
type SignNote = { subId: string; text: string; command?: string };

/* The machines whose nodes are too old for the sign-in, and the command that updates them, as the server names them. */
function oldNodes(err: unknown): { machines: string[]; command: string } | null {
  if (!(err instanceof ApiFailure) || err.reason !== 'signin_unsupported') return null;
  const { machines, command } = err.details ?? {};
  return Array.isArray(machines) && typeof command === 'string' ? { machines, command } : null;
}

/* What a sign-in that cannot start says under its plan: why, and for nodes too old for it, the command to update them. */
function signNoteOf(t: Messages, subId: string, err: unknown): SignNote {
  const old = oldNodes(err);
  return old ? { subId, text: t.subs.oldNodes(old.machines.join(', ')), command: old.command } : { subId, text: errorText(t, err) };
}

/* A sign-in that cannot start says why next to the button that was pressed, not at the top of the page. What it said last
   stays until the server answers again, so the card does not change shape while it is asked. */
async function startSignIn(t: Messages, sub: SubView, fresh: boolean, started: (s: Signing) => void, note: (n: SignNote | null) => void): Promise<void> {
  try {
    const { nodeId, hostname } = await api.post<{ nodeId: string; hostname: string }>(`/api/subscriptions/${sub.id}/signin`, { fresh });
    note(null);
    started({ subId: sub.id, nodeId, hostname });
  } catch (err) {
    note(signNoteOf(t, sub.id, err));
  }
}

/* Why the plan's last sign-in did not start or finish, under its buttons, with the command that helps when there is one. */
function SignInNote({ note }: { note: SignNote | null }) {
  const t = useT();
  if (!note) return null;
  return <>
    <p className="test failed" role="status">{note.text}</p>
    {note.command && <CommandBox command={note.command} trust={t.subs.updateTrust} />}
  </>;
}

/* Remove asks first. */
function RemoveAsk({ sub: s, controls: c }: Omit<PlanProps, 'me'>) {
  const t = useT();
  const name = subName(t, s);
  return c.asking ? <Ask text={s.kind === 'api_key' ? t.subs.removeKeyAsk(name) : t.subs.removeAsk(name)} yes={t.subs.yesRemove} onYes={() => c.remove(s)} onNo={() => c.setConfirm(null)} /> : null;
}

/* A plan works once it is ready and a machine of it is on the line. */
const broken = (s: SubView): boolean => s.status !== 'ready' || !s.online;

/* What a plan offers only while it is ready and its sign-in found no nodes too old for it, online or not: what tasks may
   spend, its fallback plans, its test, the orchestrator, and an API connection's edit. */
const works = (s: SubView, note: SignNote | null): boolean => s.status === 'ready' && !note?.command;

/* Until it works, or while its sign-in has found nodes too old for it, its card says what to do above its employees. */
const needsFix = (s: SubView, note: SignNote | null): boolean => broken(s) || Boolean(note?.command);

/* Where an offline plan waits, then what keeps one that is not ready from working; the second gives way to the nodes too
   old for its sign-in. A plan whose node finds no sign-in says what that node's check said and when, where to sign in, and
   the turns that wait for it (#2436). */
function fixLines(t: Messages, language: Language, s: SubView, old: boolean): string[] {
  const where = stateOf(s) === 'offline' ? hostContactLine(t, language, s.machines) : null;
  const why = old || s.status === 'ready' ? null : fixWords(t, s);
  const signIn = old || s.status !== 'needs_login' ? [] : signInLines(t, language, s);
  return [where, why, ...signIn].filter((line): line is string => line !== null);
}

/* The node of the plan online that found no sign-in: what it said and when, then where to sign in, then who waits. */
function signInLines(t: Messages, language: Language, s: SubView): (string | null)[] {
  const there = s.machines.find(m => m.online && m.status === 'needs_login');
  if (!there) return [];
  const notes = t.cards.notes;
  const check = there.checkedAt === undefined ? null
    : there.checkedAt === null ? notes.signInUnchecked(there.hostname) : notes.signInChecked(there.hostname, timeOf(language, there.checkedAt));
  return [check, notes.signInWhere(there.hostname, PROGRAM_NAMES[s.provider]), s.signInWaits ? notes.signInWaits(s.signInWaits) : null];
}

const timeOf = (language: Language, at: string) => new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(at));

/* What is wrong and where, or the nodes too old for its sign-in with the command that updates them, then what to do
   about it. Its owner sees the steps to its work with the one to take now, unless those nodes come first, and for a plan
   waiting for its machine the install command. */
function PlanFix(props: PlanProps) {
  const t = useT();
  const { language } = useLanguage();
  const { sub: s, me, controls: c } = props;
  const old = Boolean(c.note?.command);
  const state = planState(s);
  const title = old || (s.status === 'needs_login' && state !== 'not_connected') ? t.cards.signInTitle : t.subs.states[state];
  const actions = those(signInAction(t, props), keyAction(t, props));
  return (
    <Block wide title={title} actions={actions.length ? actions.map((a, i) => <ActionButton key={a.key} action={a} className={i ? 'act' : 'btn'} />) : undefined}>
      {fixLines(t, language, s, old).map(line => <p key={line} className="cb-line">{line}</p>)}
      <SubscriptionInstall sub={s} ownerId={me.person.id} command={c.command}
        showSteps={!old && !s.connecting && s.owner.id === me.person.id} signing={Boolean(c.signing)} onNew={() => c.newCommand(s)} />
      <SignInNote note={c.note} />
    </Block>
  );
}

type PlanTab = 'people' | 'usage' | 'machines' | 'settings';

/* The tabs of a plan's card: the counts of its employees and machines, and a mark on the tabs that show why it does not
   work. An API connection runs on the server's own node, which is no machine to count. */
function planTabs(t: Messages, s: SubView, fix: boolean): CardTab<PlanTab>[] {
  const words = t.cards.tabs;
  const down = s.machines.some(m => !m.online || m.status !== 'ready');
  return [
    { key: 'people', name: words.employees, count: s.agents?.length ?? 0, mark: fix },
    { key: 'usage', name: words.usage },
    { key: 'machines', name: words.machines, mark: fix && down, ...(s.kind === 'api_key' ? {} : { count: s.machines.length }) },
    { key: 'settings', name: t.tables.settings },
  ];
}

/* The Employees tab: what to do while the plan does not work, then those who run on it. */
function EmployeesPanel(props: PlanProps & { fix: boolean }) {
  const t = useT();
  const { sub: s, me, fix } = props;
  const agents = s.agents ?? [];
  return <>
    {fix && <div className="cb-lead"><Blocks><PlanFix {...props} /></Blocks></div>}
    {agents.length ? <RunningNow agents={agents} me={me} /> : <EmptyBlock mark={<ProviderMark provider={s.provider} protocol={s.api?.protocol} />} title={t.cards.noAgents} hint={t.cards.noAgentsHint} />}
  </>;
}

type PlanMachine = SubView['machines'][number];

/* A machine of the plan: whose the plan is, whether the machine is on the line, how the plan does there, and when it was
   last heard from while it is not. */
function MachineOfPlan({ sub: s, machine: m }: { sub: SubView; machine: PlanMachine }) {
  const t = useT();
  const { language } = useLanguage();
  const online = m.hostOnline ?? m.online;
  const state = m.online ? m.status : online ? 'not_connected' : 'offline';
  return (
    <Block title={<bdi>{m.hostname}</bdi>}>
      <Rows rows={[
        ['owner', t.tables.owner, s.owner.name],
        ['machine', t.tables.machine, <span className={`status ${online ? 'ready' : 'offline'}`}>{online ? t.machines.online : t.machines.noConnection}</span>],
        ['plan', t.subs.columns.subscription, <span className={`status ${state}`}>{t.subs.states[state]}</span>],
        ...whenRows(t, language, m, online),
      ]} />
    </Block>
  );
}

/* When the machine was last heard from while it is not on the line, and when its node last checked the sign-in for
   Hornhoof while it is: not yet, until it says it since Hornhoof started (#2436). */
function whenRows(t: Messages, language: Language, m: PlanMachine, online: boolean): (Row | false)[] {
  const heard = !online && m.hostLastSeenAt ? timeOf(language, m.hostLastSeenAt) : null;
  const checked = checkedWords(t, language, m);
  return [heard !== null && ['contact', t.subs.lastContact, <bdi>{heard}</bdi>], checked !== null && ['check', t.subs.signInChecked, <bdi>{checked}</bdi>]];
}

/* None while the node is not connected or its server keeps no such time, as an older one does. */
function checkedWords(t: Messages, language: Language, m: PlanMachine): string | null {
  if (!m.online || m.checkedAt === undefined) return null;
  return m.checkedAt === null ? t.subs.notChecked : timeOf(language, m.checkedAt);
}

/* The Machines tab: a block for each machine of the plan. */
function MachinesPanel({ sub: s }: { sub: SubView }) {
  const t = useT();
  if (s.kind === 'api_key') return <Blocks><Block wide title={t.subs.builtin}><p className="cb-note cb-row">{t.cards.builtinSmall}</p></Block></Blocks>;
  if (!s.machines.length) return <Blocks><Block wide title={t.cards.tabs.machines}><p className="cb-note cb-row">{t.subs.noMachine}</p></Block></Blocks>;
  return <Blocks>{s.machines.map(m => <MachineOfPlan key={m.id} sub={s} machine={m} />)}</Blocks>;
}

/* The head of a plan's card: its provider, name and how it is paid, its state, and at the end its limits. */
function PlanTop({ sub: s, now }: { sub: SubView; now: number }) {
  const t = useT();
  return (
    <CardTop mark={<ProviderMark provider={s.provider} protocol={s.api?.protocol} />} name={<NameWithSign name={shortName(t, s)} sign={<KindSign kind={s.kind} />} />}
      under={s.isOrchestrator && t.subs.orchestrator} aside={<PlanHeadLimits sub={s} now={now} />}>
      <SubscriptionStatus sub={s} />
    </CardTop>
  );
}

/* A plan's card (#2223): its head, then its tabs, one open at a time; its sign-in window and its forms stand under
   them. */
function SubscriptionDetails({ sub: s, me, controls, now }: PlanProps & { now: number }) {
  const t = useT();
  const fix = needsFix(s, controls.note);
  const open = controls.tab ?? 'people';
  const panels: Record<PlanTab, () => ReactNode> = {
    people: () => <EmployeesPanel sub={s} me={me} controls={controls} fix={fix} />,
    usage: () => <UsagePanel sub={s} />,
    machines: () => <MachinesPanel sub={s} />,
    settings: () => (
      <Blocks>
        <AccountBlock sub={s} me={me} controls={controls} />
        {works(s, controls.note) && <PlanFallbacks sub={s} plans={controls.plans} editable={owns(s, me) || changesApi(s, me)} onChange={list => controls.setFallbacks(s, list)} />}
        <TasksBlock sub={s} me={me} controls={controls} />
      </Blocks>
    ),
  };
  return (
    <CardFrame label={`${subName(t, s)}, ${s.owner.name}`} accent={s.isOrchestrator}
      head={<PlanTop sub={s} now={now} />}
      extra={<PlanExtra sub={s} controls={controls} now={now} />}>
      <CardTabs label={t.cards.tabs.label(subName(t, s))} tabs={planTabs(t, s, fix)} open={open} onOpen={tab => controls.openTab(s.id, tab)} marked={t.cards.tabs.marked}>
        {panels[open]()}
      </CardTabs>
    </CardFrame>
  );
}

type PlanReads = ReturnType<typeof usePlanCommands>;
type ConnectionParts = {
  setSubs: PlanReads['setSubs'];
  load: PlanReads['load'];
  run: (action: () => Promise<void>, options?: { serviceOutage?: boolean }) => Promise<void>;
  signIn: (sub: SubView, fresh: boolean) => unknown;
};

/* Where a plan's connection is after its sign-in code comes as its node says it; once it ended, the plans are read again
   and show ready or what to do. From one that stalled: a plan that signs in from Hornhoof tries again with a new sign-in,
   one that signs in on its machine has its node check the sign-in there again; or it stops. What stalled goes before the
   asking, so a step the node says before the answer comes stays. */
function usePlanConnections({ setSubs, load, run, signIn }: ConnectionParts) {
  const setConnection = (id: string, connecting: SubView['connecting']) => setSubs(list => list?.map(s => (s.id === id ? { ...s, connecting } : s)) ?? null);
  useStream(m => {
    if (m.type !== 'subscription.connecting') return;
    setConnection(m.subscriptionId, m.connecting);
    if (m.connecting === null) void load();
  });
  const retryConnection = (sub: SubView) =>
    run(async () => {
      setConnection(sub.id, null);
      if (TERMINAL_SIGNIN.has(sub.provider)) await signIn(sub, false);
      else await api.post(`/api/subscriptions/${sub.id}/connecting/retry`);
    }, { serviceOutage: true });
  const cancelConnection = (sub: SubView) =>
    run(async () => {
      setConnection(sub.id, null);
      await api.post(`/api/subscriptions/${sub.id}/connecting/cancel`);
    }, { serviceOutage: true });
  return { retryConnection, cancelConnection };
}

/* What could not load, said on top of the page: the plans' own failure stands where they would until they came. */
/* A screen's data once its load is done, so the ring keeps its least time; until then, none. */
const failureOnTop = (subs: SubView[] | null, plans: unknown, commands: unknown) => (subs ? plans ?? commands : commands);

export function Subscriptions({ me, onHome }: { me: Me; onHome?: () => void }) {
  const t = useT();
  const { language } = useLanguage();
  const now = useNow();
  const [connecting, setConnecting] = useState(false);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [tests, setTests] = useState<Record<string, Test>>({});
  const [failure, setFailure] = useState<unknown>(null);
  const [signing, setSigning] = useState<Signing | null>(null);
  /* Why the last sign-in of a plan did not finish. */
  const [signNote, setSignNote] = useState<SignNote | null>(null);
  const [keyFor, setKeyFor] = useState<string | null>(null);
  const [editFor, setEditFor] = useState<string | null>(null);
  const [connectingApi, setConnectingApi] = useState(false);
  /* The tab each card shows, kept while the card is drawn again. */
  const [tabs, setTabs] = useState<Record<string, PlanTab>>({});
  const live = useRef(true);
  const polls = useRef(new Map<ReturnType<typeof setTimeout>, () => void>());
  useEffect(() => {
    live.current = true;
    const pending = polls.current;
    return () => {
      live.current = false;
      for (const cancel of pending.values()) cancel();
      pending.clear();
    };
  }, []);

  const { subs, setSubs, apiPlaces, commands, load, connected, newCommand: requestCommand, dismissCommand, failure: readFailure, commandsFailure } = usePlanCommands(live);
  /* The plans come with the shared indicator where they will stand, and say why when they do not. */
  const plansLoad = useLoad([{ data: subs, failure: readFailure, load }]);
  const plans = doneOf(subs, plansLoad);
  const heldPlans = useHeldPlans(plans);
  /* Where this person connects an API key: anywhere with the whole company, else only in the departments they run. */
  const places = me.person.scopeKind === 'company' ? null : apiPlaces ?? [];
  const newCommand = (sub: SubView) => run(() => requestCommand(sub));
  const onConnected = (shown: ActiveCommand, added: SubView[]) => { setConnecting(false); connected(shown, added); };

  async function run(action: () => Promise<void>, { serviceOutage = false } = {}) {
    setFailure(null);
    try {
      await action();
    } catch (err) {
      if (!serviceOutage || !isAway(err)) setFailure(err);
    }
  }

  const setTest = (id: string, test: Test) => live.current && setTests(all => ({ ...all, [id]: test }));

  function sleep() {
    return new Promise<void>(resolve => {
      const timer = setTimeout(() => {
        polls.current.delete(timer);
        resolve();
      }, POLL_MS);
      polls.current.set(timer, () => {
        clearTimeout(timer);
        resolve();
      });
    });
  }

  async function runTest(sub: SubView) {
    setTest(sub.id, { phase: 'running' });
    try {
      let { job } = await api.post<{ job: JobView }>(`/api/subscriptions/${sub.id}/test`);
      const started = Date.now();
      while (job.status === 'queued' || job.status === 'running') {
        if (!live.current) return;
        if (Date.now() - started > POLL_LIMIT_MS) return setTest(sub.id, { phase: 'failed', text: t.subs.testErrors.tooLong, tail: null });
        await sleep();
        if (!live.current) return;
        job = (await api.get<{ job: JobView }>(`/api/jobs/${job.id}`)).job;
      }
      setTest(sub.id, finished(t, language, sub, job));
    } catch (err) {
      setTest(sub.id, { phase: 'failed', text: errorText(t, err), tail: null });
    }
  }

  const makeOrchestrator = (sub: SubView) =>
    run(async () => {
      const { subscription } = await api.post<{ subscription: SubView }>(`/api/subscriptions/${sub.id}/orchestrator`);
      setSubs(list => replaceSubscription(list, subscription, 'orchestrator'));
    });

  const setBudget = (sub: SubView, budget: number | null) =>
    run(async () => {
      const { subscription } = await api.patch<{ subscription: SubView }>(`/api/subscriptions/${sub.id}`, { budget });
      setSubs(list => replaceSubscription(list, subscription, 'update'));
    });

  const setTurnLimit = async (sub: SubView, turnLimit: number): Promise<boolean> => {
    let kept = false;
    await run(async () => {
      const { subscription } = await api.patch<{ subscription: SubView }>(`/api/subscriptions/${sub.id}`, { turnLimit });
      setSubs(list => replaceSubscription(list, subscription, 'update'));
      kept = true;
    });
    return kept;
  };

  const setFallbacks = (sub: SubView, fallbacks: PlanFallback[]) =>
    run(async () => {
      const { subscription } = await api.patch<{ subscription: SubView }>(`/api/subscriptions/${sub.id}`, { fallbacks });
      setSubs(list => replaceSubscription(list, subscription, 'update'));
    });

  const signIn = (sub: SubView, fresh: boolean) => startSignIn(t, sub, fresh, setSigning, setSignNote);

  const stopSignIn = (on: Signing) =>
    run(async () => {
      await api.post(`/api/subscriptions/${on.subId}/signin/stop`, { nodeId: on.nodeId });
      setSigning(null);
    });

  const endSignIn = (on: Signing, error: string | null) => {
    setSigning(null);
    setSignNote(error ? { subId: on.subId, text: error } : null);
    void load();
  };

  const { retryConnection, cancelConnection } = usePlanConnections({ setSubs, load, run, signIn });

  const remove = (sub: SubView) =>
    run(async () => {
      setConfirm(null);
      await api.del(`/api/subscriptions/${sub.id}`);
      await load();
    });

  if (unavailableFailure(readFailure)) return <RouteUnavailable onHome={onHome} />;

  return (
    <section className="people subs">
      <header className="people-head">
        <div>
          <h1>{t.subs.heading}</h1>
          <p className="muted">{t.subs.intro}</p>
        </div>
        {(!connecting || !connectingApi) && (
          <div className="head-actions">
            {!connecting && <button className="btn" type="button" onClick={() => setConnecting(true)}>{t.subs.connect}</button>}
            {!connectingApi && (places === null || places.length > 0) && <button className="btn ghost" type="button" onClick={() => setConnectingApi(true)}>{t.subs.connectApi}</button>}
          </div>
        )}
      </header>

      {connecting && <ConnectPanel onCommand={onConnected} onDone={() => setConnecting(false)} onSkip={() => setConnecting(false)} skipLabel={t.common.cancel} />}
      {connectingApi && (
        <Edge className="panel form-card" cut={12}>
          <div className="form-head">
            <h2 className="form-title">{t.subs.connectApi}</h2>
            <p className="muted">{t.subs.apiIntro}</p>
          </div>
          <ApiForm places={places} onSaved={() => { setConnectingApi(false); void load(); }} onCancel={() => setConnectingApi(false)} />
        </Edge>
      )}
      <SubscriptionCommandBlocks subscriptions={subs ?? []} commands={commands ?? []} now={now} onDone={(command, id) => void run(() => dismissCommand(command, id))} />
      <LoadFailure failure={failureOnTop(subs, readFailure, commandsFailure)} />
      {!plans && <HeldTable load={plansLoad} columns={subscriptionColumns(t, now)} search={plansSearch(t, language)} rows={heldPlans} />}
      {failure !== null && <p className="alert" role="alert">{errorText(t, failure)}</p>}

      {/* The plans show once their load is done: until then the ring holds their room for at least its least time. */}
      {plans && plans.length === 0 && <p className="muted">{t.subs.empty}</p>}
      {plans && plans.length > 0 && (
        <SortTable
          rows={plans}
          columns={subscriptionColumns(t, now)}
          name={s => subName(t, s)}
          initialSort={{ key: 'status', direction: 1 }}
          search={plansSearch(t, language)}
          filters={subscriptionFilters(t, plans)}
          card={s => <SubscriptionDetails sub={s} me={me} now={now} controls={{
            command: commands ? commandForPlan(commands, s, now) : undefined,
            test: tests[s.id], asking: confirm === s.id,
            signing: signing?.subId === s.id ? signing : null,
            note: signNote?.subId === s.id ? signNote : null,
            keying: keyFor === s.id,
            tab: tabs[s.id], openTab: (id, tab) => setTabs(all => ({ ...all, [id]: tab })),
            editing: editFor === s.id, setEditFor,
            saved: subscription => { setEditFor(null); setSubs(list => replaceSubscription(list, subscription, 'update')); }, places,
            setBudget, setTurnLimit, setFallbacks, plans, runTest, makeOrchestrator, signIn, setKeyFor, newCommand, setConfirm, remove, endSignIn, stopSignIn, retryConnection, cancelConnection,
            done: () => { setKeyFor(null); void load(); },
          }} />}
        />
      )}
    </section>
  );
}
