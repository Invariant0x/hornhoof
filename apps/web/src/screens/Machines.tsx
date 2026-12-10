import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { ioDrivingFigure, type NodeLoad, type TurnThrottle } from '@hornhoof/protocol';
import { ApiFailure, api } from '../api';
import { deptLabel, errorText, useLanguage, useT, type Language, type Messages } from '../i18n';
import { PROVIDER_NAMES } from '../providers';
import type { BuiltinView, CopiesView, DataView, MachineDepartment, MachineView, Me, MoveView, OldDatabaseView, SubView, TlsView, Unfit } from '../types';
import { Ask } from '../ui/Ask';
import { Bar, Share } from '../ui/Bar';
import { Block, Blocks, CardTop, EmptyBlock, Halves, Meter, Rows, Warning, type Row } from '../ui/CardBlocks';
import { ActiveCommandPanel, CommandBox, CommandLifetime, hideShownCommand, liveCommand, loadMachineCommands, openCommandIds, toActiveCommand, type ActiveCommand } from '../ui/CommandBox';
import { Edge } from '../ui/Edge';
import { takeEscape } from '../ui/escape';
import { Field } from '../ui/Field';
import { LoadFailure } from '../ui/LoadFailure';
import { doneOf, Idle, useHeldRows, useLoad, type Load } from '../ui/Loading';
import { latestAnswers, useStream } from '../live';
import { CardFrame, Facts, MachineMark } from '../ui/Cards';
import { CardTabs, type CardTab } from '../ui/CardTabs';
import { ProviderMark } from '../ui/icons';
import { AgentsCell, agentAmounts, RunningNow } from '../ui/RunningNow';
import { providerFilter, type FilterGroup } from '../ui/TableTools';
import { HeldTable, SortTable, type TableColumn } from '../ui/SortTable';
import type { TableSearch } from '../ui/TableTools';
import { clock, shortName, subName } from '../ui/subscription';
import { MachineAccessBlock } from '../ui/MachineAccessBlock';
import { useNow } from '../ui/reset';
import { MachineConnections } from '../ui/MachineConnections';
import { ProgramVersions } from '../ui/ProgramVersions';
import { TickBox } from '../ui/TickBox';
import { DrainLine, DrainMark } from '../ui/MachineDrain';
import { diskGigabytes, DiskParts, gigabytes, LowDisk, type FolderRow } from '../ui/MachineDisk';
import { diskAdmissionTrouble, hasMachineDiskReport, MachineDiskResources } from '../ui/MachineDiskResources';
import { LimitSummary } from '../ui/PlanLimits';
import { RouteUnavailable, unavailableFailure, type CardRoute } from './RouteUnavailable';
import { addablePlans, machinePool, machineRows, type MachineRow } from './machine-rows';
import { everyVisible } from '../guard';
import { Phones } from '../ui/Phones';
import { sayIf } from '@hornhoof/protocol';

const REFRESH_MS = 5000;
/* Docker's system on a Mac keeps a little of what it is given, so only a clear gap says it was set smaller. */
const SMALLER = 1.1;

/* The link's certificate is warned about this long before it ends. */
const CERT_WARNING_MS = 14 * 24 * 3600_000;

const SYSTEMS: Record<string, string> = { darwin: 'macOS', linux: 'Linux' };

/* Each node's working folders by the name of the plan it serves, as its card names the plan; none for the machine's own node. */
const folderRows = (t: Messages, row: MachineRow, subs: SubView[]): FolderRow[] =>
  (row.folders ?? []).map(({ plan, bytes }) => {
    const sub = subs.find(s => s.id === plan);
    const provider = row.plans.find(p => p.id === plan)?.provider;
    return { plan: sub ? [subName(t, sub), sub.tier].filter(Boolean).join(' ') : provider ? PROVIDER_NAMES[provider] : null, bytes };
  });

/* The machine's disk by part, while it is on the line and its nodes say it, for a node with no machine-wide report: where
   that report comes, its section below holds the one figure of Hornhoof's use (#2375). */
function MachineDisk({ row, subs }: { row: MachineRow; subs: SubView[] }) {
  const t = useT();
  const disk = row.online && !hasMachineDiskReport(row) ? row.load?.disk : undefined;
  return disk ? <DiskParts disk={disk} replicas={row.replicas ?? null} folders={folderRows(t, row, subs)} copyNames={row.copyNames} /> : null;
}

const busyShare = (load: number, cpus: number) => Math.min(100, Math.round((load / Math.max(1, cpus)) * 100));

/* The date the link's certificate ends, when that is near and the machine has not renewed it. */
function endingSoon(tls: TlsView | null, now: number): string | null {
  if (!tls?.expiresAt) return null;
  const ends = Date.parse(tls.expiresAt);
  return ends - now < CERT_WARNING_MS ? tls.expiresAt : null;
}

/* The link's certificate runs out soon: people who see the whole company are told above the list. */
function CertificateWarning({ ends }: { ends: string }) {
  const t = useT();
  const { language } = useLanguage();
  return <p className="alert" role="status">{t.machines.certEnds(new Date(ends).toLocaleDateString(language))}</p>;
}

/* The link's encryption as the server says, only for people who see the whole company; an answer that fails says nothing. */
function useLinkTls(me: Me): TlsView | null {
  const [tls, setTls] = useState<TlsView | null>(null);
  const whole = me.person.scopeKind === 'company';
  useEffect(() => {
    if (!whole) return;
    let live = true;
    api
      .get<{ tls?: TlsView | null }>('/api/link')
      .then(found => live && setTls(found.tls ?? null))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [whole]);
  return tls;
}

const secondsSince = (iso: string) => Math.max(0, (Date.now() - Date.parse(iso)) / 1000);

/* How long ago something was that is at least a minute old, in the largest unit that says it. */
function ago(language: Language, s: number): string {
  const rtf = new Intl.RelativeTimeFormat(language, { numeric: 'auto' });
  if (s < 3600) return rtf.format(-Math.round(s / 60), 'minute');
  if (s < 86400) return rtf.format(-Math.round(s / 3600), 'hour');
  return rtf.format(-Math.round(s / 86400), 'day');
}

function lastSeen(t: Messages, language: Language, iso: string | null): string {
  if (!iso) return t.machines.notSeen;
  const s = secondsSince(iso);
  return s < 60 ? t.machines.lastSeenNow : t.machines.lastSeen(ago(language, s));
}

/* The company's machines as one: how many are online, and the processors and memory of those that are. */
function Pool({ loads, online, all }: { loads: NodeLoad[]; online: number; all: number }) {
  const t = useT();
  const { language } = useLanguage();
  const sum = (pick: (l: NodeLoad) => number) => loads.reduce((n, l) => n + pick(l), 0);
  const cores = sum(l => l.cpus);
  return (
    <section aria-label={t.machines.pool}>
      <Edge className="pool" cut={12}>
        <Facts
          className="pool-facts"
          items={[
            [t.machines.poolOnline, <bdi>{t.machines.of(online, all)}</bdi>],
            [t.machines.poolCores, cores ? <bdi>{cores}</bdi> : t.machines.unknown],
            [t.machines.poolMemory, loads.length ? <bdi>{t.machines.gbOf(gigabytes(language, sum(l => l.memFree)), gigabytes(language, sum(l => l.memTotal)))}</bdi> : t.machines.unknown],
            [t.machines.poolBusy, cores ? <bdi><Share>{t.machines.percent(busyShare(sum(l => l.load), cores))}</Share></bdi> : t.machines.unknown],
          ]}
        />
      </Edge>
    </section>
  );
}

/* The pool's frame while the machines come: its names at once, idle bars where its figures will stand. */
function HeldPool() {
  const t = useT();
  const idle = <Idle w="6ch" />;
  return (
    <section className="held-pool" aria-label={t.machines.pool} aria-busy="true">
      <Edge className="pool" cut={12}>
        <Facts className="pool-facts" items={[[t.machines.poolOnline, idle], [t.machines.poolCores, idle], [t.machines.poolMemory, idle], [t.machines.poolBusy, idle]]} />
      </Edge>
    </section>
  );
}

/* A list with no count kept for the session holds this many machines. */
const HELD_MACHINES = 3;

type BodyProps = {
  me: Me; shown: MachineView[] | null; load: Load; builtin: BuiltinView | null; pool: ReturnType<typeof machinePool>; copies: CopiesView | null;
  held: number; columns: TableColumn<MachineRow>[]; search: TableSearch<MachineRow>; table: ReactNode;
};

/* The machines once they came: the pool, the table or that there are none, where Hornhoof keeps copies, and the phones.
   While they come, the pool's frame and the table are held in their place (style book 1.5, section 4; Design #1656). */
function MachinesBody({ me, shown, load, builtin, pool, copies, held, columns, search, table }: BodyProps) {
  const t = useT();
  if (!shown) return <><HeldPool /><HeldTable load={load} columns={columns} search={search} rows={held} /></>;
  return <>
    <Pool {...pool} />
    {shown.length === 0 && !builtin ? <p className="muted">{t.machines.noMachines}</p> : table}
    {/* Under the table: it comes with the machines, so nothing above them moves when they come. */}
    {copies && <div className="machines-copies"><CopiesLine copies={copies} /></div>}
    <Phones me={me} machines={shown} />
  </>;
}

/* A reading in words over its share, in the warning colour where it is the machine's problem; no bar where the whole it
   is a share of reads as nothing. */
function Reading({ words, used, warn }: { words: string; used: number | null; warn?: boolean }) {
  return <span className="cb-meter"><bdi>{words}</bdi>{used !== null && <Meter used={used} warn={warn} />}</span>;
}

const usedShare = (free: number, total: number) => (total > 0 ? 1 - free / total : null);

/* What the machine reads of itself now: its load, free memory and disk over their bars, and its processor. */
function nowRows(t: Messages, language: Language, load: NodeLoad): Row[] {
  const gb = (bytes: number) => gigabytes(language, bytes);
  const busy = busyShare(load.load, load.cpus);
  const less = load.hostMemory !== undefined && load.hostMemory > load.memTotal * SMALLER;
  const memory = t.machines.gbFree(gb(load.memFree), gb(load.memTotal)) + (less ? `, ${t.machines.machineHas(gb(load.hostMemory!))}` : '');
  const fewer = load.hostCpus !== undefined && load.hostCpus > load.cpus;
  const processor = [load.cpuModel, t.machines.cores(load.cpus), fewer ? t.cards.hostCores(load.hostCpus!) : null].filter(Boolean).join(', ');
  return [
    ['load', t.machines.load, <Reading words={t.machines.loadOf(busy, load.cpus)} used={busy / 100} />],
    ['memory', t.machines.memory, <Reading words={memory} used={usedShare(load.memFree, load.memTotal)} />],
    ['disk', t.machines.disk, diskReading(t, language, load)],
    ['processor', t.machines.processor, <bdi>{processor}</bdi>],
  ];
}

const figure = (language: Language, value: number) =>
  new Intl.NumberFormat(language, { maximumFractionDigits: 2 }).format(value);

/* The IO figure named is the one that crossed its threshold: some.avg60 where it, not full, lowered the ceiling. */
function ioReason(t: Messages, language: Language, throttle: TurnThrottle): string | null {
  const driving = ioDrivingFigure(throttle);
  if (!driving) return null;
  return (driving.line === 'some' ? t.machines.turnReasonIoSome : t.machines.turnReasonIo)(figure(language, driving.pct));
}

function throttleReason(t: Messages, language: Language, throttle: TurnThrottle): string {
  const io = ioReason(t, language, throttle);
  const temp =
    throttle.tempCelsius === null
      ? null
      : throttle.tempLimitCelsius !== null
        ? t.machines.turnReasonTemp(figure(language, throttle.tempCelsius), figure(language, throttle.tempLimitCelsius))
        : t.machines.turnReasonTempPlain(figure(language, throttle.tempCelsius));
  if (io && temp) return t.machines.turnReasonBoth(io, temp);
  return io ?? temp ?? '';
}

/* How many turns of all its plans and departments, the company's API keys' with them, run on the machine against its
   ceiling (#2309), with the disk IO or temperature reason when lowered (#2395); nothing while it said nothing of its processors. */
function turnRows(t: Messages, language: Language, { turns }: MachineRow): Row[] {
  if (!turns) return [];
  const words = turns.throttle
    ? t.machines.turnsLowered(
        figure(language, turns.running),
        figure(language, turns.ceiling),
        figure(language, turns.throttle.baseCeiling),
        throttleReason(t, language, turns.throttle),
      )
    : t.machines.turnsOf(turns.running, turns.ceiling);
  return [['turns', t.machines.turns, <bdi>{words}</bdi>]];
}

function diskReading(t: Messages, language: Language, load: NodeLoad): ReactNode {
  const { diskFree, diskTotal } = load;
  if (diskFree === undefined || diskTotal === undefined) return t.machines.unknown;
  const gb = (bytes: number) => diskGigabytes(language, bytes);
  return <Reading words={t.machines.gbFree(gb(diskFree), gb(diskTotal))} used={usedShare(diskFree, diskTotal)} warn={Boolean(load.disk?.low)} />;
}

/* Whether Hornhoof on the machine was set smaller than the machine itself, in processors or memory. */
const setSmaller = (load: NodeLoad) => (load.hostCpus !== undefined && load.hostCpus > load.cpus) || (load.hostMemory !== undefined && load.hostMemory > load.memTotal * SMALLER);

/* What is wrong with the machine's resources, in words: what its readings show while they are there, then its nodes not
   back from an update, its browser, its checks and the machines whose connections the server did not take. */
const onlineThrottle = (row: MachineRow): TurnThrottle | null => (row.online ? (row.turns?.throttle ?? null) : null);

const turnWarning = (t: Messages, row: MachineRow): string[] =>
  onlineThrottle(row) ? [t.machines.turnsLoweredNote] : [];

function resourceWarnings(t: Messages, language: Language, row: MachineRow, load: NodeLoad | null): string[] {
  return [
    load && setSmaller(load) ? (row.os === 'darwin' ? t.machines.smallerMac : t.machines.smaller) : null,
    load?.memoryShort ? t.machines.memoryShort : null,
    ...turnWarning(t, row),
    ...notBackNotes(t, language, row),
    row.browserError ? t.machines.browserFailedNote(row.browserError) : null,
    row.checkError ?? null,
    ...row.refusedBy.map(name => t.machines.refuses(row.hostname, name)),
  ].filter((line): line is string => Boolean(line));
}

/* The Resources tab: what the machine reads of itself now, with its turns against its ceiling, beside its disk by part;
   while it is offline, or has not said, the empty block. What is wrong stands under the readings. */
function ResourcesPanel({ row, subs, me, refresh }: { row: MachineRow; subs: SubView[]; me: Me; refresh: () => Promise<void> }) {
  const t = useT();
  const { language } = useLanguage();
  const load = row.online ? row.load : null;
  const warnings = resourceWarnings(t, language, row, load).map(line => <Warning key={line}>{line}</Warning>);
  const builtin = row.server && <p className="cb-note">{row.source ? t.machines.builtinHere : t.machines.builtinAbout}</p>;
  if (!load) return <>
    <EmptyBlock title={t.cards.notKnown} hint={row.online ? undefined : t.cards.notKnownHint} />
    {(warnings.length > 0 || builtin) && <Blocks><Block wide title={t.cards.now}>{builtin}{warnings}</Block></Blocks>}
    <MachineDiskResources row={row} me={me} refresh={refresh} />
  </>;
  return <>
    <Blocks>
      <Block title={t.cards.now}><Rows rows={[...nowRows(t, language, load), ...turnRows(t, language, row)]} />{builtin}{warnings}</Block>
      <MachineDisk row={row} subs={subs} />
    </Blocks>
    <MachineDiskResources row={row} me={me} refresh={refresh} />
  </>;
}

/* The Employees tab: those whose program runs on the machine and the parts of runs it takes, also while it is offline, as
   the server still names them; the empty block says it is offline only when nobody is there. */
function EmployeesPanel({ row, me }: { row: MachineRow; me: Me }) {
  const t = useT();
  const { agents, parts } = row.running;
  if (agents.length || parts.length) return <RunningNow agents={agents} parts={parts} me={me} marks />;
  return row.online ? <EmptyBlock title={t.machines.nothing} hint={t.running.nothingHint} /> : <EmptyBlock title={t.running.offlineNothing} hint={t.running.offlineHint} />;
}

type RowPlan = MachineView['plans'][number];

/* A plan on the machine: its mark and name; its state there in words, its limits and its owner. On a machine on the line
   whose node of the plan is not, the node says so in words of its own, not the machine's Offline (#2161). */
function planRow(t: Messages, plan: RowPlan, sub: SubView | undefined, online: boolean, now: number): Row {
  const state = !online ? 'offline' : plan.online ? plan.status : sub?.kind === 'api_key' ? 'offline' : 'not_connected';
  const name = sub ? shortName(t, sub) : PROVIDER_NAMES[plan.provider];
  return [
    plan.id,
    <span className="cb-mark-name"><ProviderMark provider={plan.provider} /><span>{name}</span></span>,
    <><span className={`status ${state}`}>{t.subs.states[state]}</span>{sub && <LimitSummary sub={sub} now={now} ready={state === 'ready'} />}{sub?.owner.name && <span className="muted">{sub.owner.name}</span>}</>,
  ];
}

function machineColumns(t: Messages, language: Language, priority: boolean): TableColumn<MachineRow>[] {
  const load = (m: MachineRow) => m.online && m.load ? busyShare(m.load.load, m.load.cpus) : null;
  const place: TableColumn<MachineRow>[] = priority ? [{ key: 'priority', label: t.cards.priority, direction: 1, className: 'k-prio', lead: true, value: placeOf, cell: m => <PriorityCell row={m} /> }] : [];
  return [
    ...place,
    { key: 'name', label: t.tables.machine, direction: 1, value: m => m.hostname, cell: m => <><span className="nm"><b>{m.hostname}</b></span>{m.server && <Leader />}<DrainMark drain={m.drain} /><OffChecks row={m} /><OtherBuild row={m} /><NotBack row={m} /><BrowserIssue row={m} /><CheckIssue row={m} /><LowDisk row={m} /><NoReport row={m} /></> },
    { key: 'owner', label: t.machines.owner, direction: 1, value: m => m.owner?.name ?? null, cell: m => m.owner?.name },
    { key: 'status', label: t.tables.status, direction: 1, value: m => m.online ? 0 : 1, className: 'k-status', cell: m => m.online ? <span className="status ready">{t.machines.online}</span> : <span className="status offline" title={lastSeen(t, language, m.lastSeenAt)}>{t.machines.noConnection}</span> },
    { key: 'load', label: t.machines.load, direction: -1, value: load, cell: m => load(m) === null ? t.machines.unknown : <span className="cell-load"><Bar used={load(m)! / 100} /><b><bdi>{t.machines.percent(load(m)!)}</bdi></b></span> },
    { key: 'memory', label: t.tables.freeMemory, direction: -1, value: m => m.online ? m.load?.memFree ?? null : null, cell: m => m.online && m.load ? <bdi>{t.machines.gbOf(gigabytes(language, m.load.memFree), gigabytes(language, m.load.memTotal))}</bdi> : t.machines.unknown },
    { key: 'plans', label: t.tables.plans, direction: -1, value: m => m.plans.length, cell: m => <span className="marks">{m.plans.length ? m.plans.map(p => <span key={p.id} className={!m.online || !p.online || p.status !== 'ready' ? 'dim' : undefined}><ProviderMark provider={p.provider} /></span>) : 0}</span> },
    { key: 'agents', label: t.tables.agents, direction: -1, value: m => agentAmounts(m.running.agents), cell: m => <AgentsCell agents={m.running.agents} /> },
    { key: 'tests', label: t.tables.tests, direction: -1, value: m => m.lendsTests === null ? null : Number(m.lendsTests), cell: m => m.lendsTests === null ? null : m.lendsTests ? t.tables.lent : t.tables.notLent },
  ];
}

function machineFilters(t: Messages): FilterGroup<MachineRow>[] {
  const groups: FilterGroup<MachineRow>[] = [
    providerFilter(t.tables.provider, m => m.plans.map(p => p.provider)),
    { key: 'status', label: t.tables.status, values: m => [m.online ? 'online' : 'offline'], text: value => value === 'online' ? t.machines.online : t.machines.noConnection },
    { key: 'tests', label: t.tables.testFilters, values: m => m.lendsTests ? ['lent'] : [], text: () => t.tables.lentFilter, single: true },
  ];
  return groups.map(group => ({ ...group, all: t.tables.all }));
}

function machineSearch(t: Messages, language: Language, subs: SubView[], row: MachineRow): string {
  const plans = row.plans.map(p => { const s = subs.find(s => s.id === p.id); return s ? subName(t, s) : PROVIDER_NAMES[p.provider]; });
  return [row.hostname, row.owner?.name, ...plans, ...row.running.agents.flatMap(a => [a.name, sayIf(a.title, language), a.department?.name])].join(' ');
}

/* A machine's place in the order the server passes on in: 1 where the server runs, whatever that machine's own row
   says, and none for a machine that takes no part. */
const placeOf = (row: MachineRow): number | null => (row.server ? 1 : row.data?.number ?? null);

/* Why a machine has no number: left out by its owner, the reason the card gives where there is one, or that it cannot
   take the server. */
function dashWhy(t: Messages, row: MachineRow): string {
  const p = t.machines.priority, unfit = row.data?.unfit ?? null;
  if (row.data?.pin === 'none') return p.why.out;
  return unfit ? p.unfit.lead(unfitText(t, unfit, row.hostname)) : p.cannot;
}

/* The number in its box, the server's filled; or a dash that says why there is none. */
function PriorityCell({ row }: { row: MachineRow }) {
  const t = useT();
  const number = placeOf(row);
  if (number !== null) return <span className={number === 1 ? 'pn one' : 'pn'} title={!row.server && typeof row.data?.pin === 'number' ? t.machines.priority.why.pinned : undefined}>{number}</span>;
  const why = dashWhy(t, row);
  return <><span className="pdash" title={why} aria-hidden="true" /><span className="sr">{why}</span></>;
}

/* The machine the company's server runs on now. */
function Leader() {
  const t = useT();
  return <span className="badge lead" title={t.machines.leaderAbout}>{t.machines.leader}</span>;
}

/* The builds of a machine's nodes that are not the server's, and the server's, by their short commits. */
function builds(t: Messages, other: NonNullable<MachineView['otherBuild']>): [nodes: string, server: string] {
  const short = (build: string | null) => build?.slice(0, 7) ?? t.machines.olderBuild;
  return [other.nodes.map(short).join(', '), short(other.server)];
}

/* Why a machine's nodes are not the server's build, as the mark's title says it. */
const buildNote = (t: Messages, other: NonNullable<MachineView['otherBuild']>) => t.machines.otherBuildNote(...builds(t, other));

/* The mark of a machine whose nodes are not the server's build, in its row and its card. */
function OtherBuild({ row }: { row: MachineRow }) {
  const t = useT();
  return row.otherBuild ? <span className="badge old" title={buildNote(t, row.otherBuild)}>{t.machines.otherBuild}</span> : null;
}

/* The mark of a machine its owner took back from the company's runs, in its row and its card; the server's own card on
   no machine of the company lends always and has none. */
function OffChecks({ row }: { row: MachineRow }) {
  const t = useT();
  return row.lendsTests === false ? <span className="badge off" title={t.machines.offChecksNote}>{t.machines.offChecks}</span> : null;
}

/* The mark of a machine whose reports stopped, with how long ago the last one came, in its row and its card. */
function NoReport({ row }: { row: MachineRow }) {
  const t = useT();
  const { language } = useLanguage();
  return row.silentSince ? <span className="badge old">{t.machines.noReport(ago(language, secondsSince(row.silentSince)))}</span> : null;
}

function CheckIssue({ row }: { row: MachineRow }) {
  const t = useT();
  return row.checkError ? <span className="badge old" title={row.checkError}>{t.machines.checksPaused}</span> : null;
}

function BrowserIssue({ row }: { row: MachineRow }) {
  const t = useT();
  return row.browserError ? <span className="badge old" title={t.machines.browserFailedNote(row.browserError)}>{t.machines.browserFailed}</span> : null;
}

/* What each node that did not come back from an update says, in words. */
const notBackNotes = (t: Messages, language: Language, row: MachineRow) =>
  (row.notBack ?? []).map(node => t.machines.notBackNote(node.provider && PROVIDER_NAMES[node.provider], clock(language, node.since)!));

/* The mark of a machine with a node that did not come back from an update, in its row and its card. */
function NotBack({ row }: { row: MachineRow }) {
  const t = useT();
  const { language } = useLanguage();
  return row.notBack ? <span className="badge old" title={notBackNotes(t, language, row).join(' ')}>{t.machines.notBack}</span> : null;
}

type MachineControls = {
  picking: string | null;
  addCommands: Record<string, ActiveCommand>;
  coreCommands: Record<string, ActiveCommand>;
  makeCore: (machine: MachineView) => unknown;
  cancelCore: (machineId: string, id: string) => unknown;
  confirm: string | null;
  setPicking: (machineId: string | null) => void;
  setConfirm: (id: string | null) => void;
  addPlan: (machine: MachineView, sub: SubView) => unknown;
  /* Installs a plan's node again on the machine after its install was lost (#2403); asked first, as it ends the old key. */
  restorePlan: (machine: MachineView, planId: string) => unknown;
  cancelAdd: (machineId: string, id: string) => unknown;
  lend: (machine: MachineView, value: boolean) => unknown;
  keepBackups: (machine: MachineView, value: boolean) => unknown;
  setArea: (id: string, bytes: number | null) => unknown;
  /* The departments this person may tick on a machine, and the ticking. */
  departments: MachineDepartment[];
  setDepartments: (machine: MachineView, ids: string[]) => unknown;
  disconnect: (machine: MachineView) => unknown;
  refresh: () => Promise<void>;
  fail: (err: unknown) => void;
  /* The tab open on each machine's card, by the machine's id, kept above the cards so a refresh leaves it. */
  tabs: Record<string, MachineTab>;
  openTab: (machineId: string, tab: MachineTab) => void;
};

type MachineTab = 'people' | 'resources' | 'plans' | 'settings' | 'connections';

/* A setting of the machine's owner as a box to tick, for whoever may set it, else in words. */
function OwnerTick({ editable, label, words, said, checked, onChange }: { editable: boolean; label: string; words: string; said: string; checked: boolean; onChange: (value: boolean) => void }) {
  if (!editable) return <span className="muted">{said}</span>;
  return (
    <label className="lend">
      <TickBox aria-label={label} checked={checked} onChange={e => onChange(e.target.checked)} />
      <span aria-hidden="true">{words}</span>
    </label>
  );
}

/* The test runs the machine takes, and on a machine with the company's core, the backups it keeps and holds. */
function useRows(t: Messages, m: MachineView, editable: boolean, controls: MachineControls): Row[] {
  const lends = <OwnerTick editable={editable} label={t.machines.lendLabel(m.hostname)} words={t.machines.lend} said={m.lendsTests ? t.machines.lent : t.machines.notLent} checked={m.lendsTests} onChange={value => controls.lend(m, value)} />;
  const rows: Row[] = [['tests', t.running.testGroup, lends]];
  if (typeof m.keepsBackups !== 'boolean') return rows;
  const keeps = <OwnerTick editable={editable} label={t.machines.keepBackupsLabel(m.hostname)} words={t.machines.keepBackups} said={m.keepsBackups ? t.machines.keepsBackups : t.machines.keepsNoBackups} checked={m.keepsBackups} onChange={value => controls.keepBackups(m, value)} />;
  const held = m.heldBackups ?? 0;
  return [...rows, ['backups', t.backups.title, <>{keeps}{held > 0 && <span className="muted">{t.machines.backupsHeld(held)}</span>}</>]];
}

const GIB = 1024 ** 3;
/* The area a machine gives the company's files unless its owner set another, as the server's files/area.ts has it. */
const DEFAULT_AREA = 10 * GIB;
const AREAS = [5, 10, 20, 50, 100, 200, 500].map(n => n * GIB);

type Store = NonNullable<MachineRow['fileStore']>;

/* The choice of the area of the machine's disk the company's files may take. */
function AreaSelect({ row, store, controls }: { row: MachineRow; store: Store; controls: MachineControls }) {
  const t = useT();
  const { language } = useLanguage();
  const gb = (bytes: number) => gigabytes(language, bytes);
  const sizes = [...new Set([...AREAS, ...(store.limitBytes ? [store.limitBytes] : [])])].sort((a, b) => a - b);
  return (
    <span className="cb-select">
      <select aria-label={t.machines.filesAreaLabel(row.hostname)} value={store.limitBytes === null ? 'default' : String(store.limitBytes)}
        onChange={e => controls.setArea(store.id, e.target.value === 'default' ? null : Number(e.target.value))}>
        <option value="default">{t.machines.filesAreaDefault(gb(DEFAULT_AREA))}</option>
        <option value="0">{t.machines.filesAreaNone}</option>
        {sizes.map(bytes => <option key={bytes} value={String(bytes)}>{t.machines.filesAreaSize(gb(bytes))}</option>)}
      </select>
    </span>
  );
}

/* The area of the machine's disk the company's files may take, and what they take there, with the disk's free room as the
   machine last said it, also while it is offline. Its owner, or someone who sees the whole company, sets it on a computer
   someone joined; the CEO, on the server's own. */
function filesRows(t: Messages, language: Language, row: MachineRow, store: Store, editable: boolean, controls: MachineControls): Row[] {
  const gb = (bytes: number) => gigabytes(language, bytes);
  const room = editable ? <AreaSelect row={row} store={store} controls={controls} />
    : <span>{store.areaBytes === 0 ? t.machines.filesAreaNone : t.machines.filesAreaSize(gb(store.areaBytes))}</span>;
  const used = gb(store.usedBytes);
  const area = gb(store.areaBytes);
  const taken = store.diskFree !== null ? t.machines.filesUsedFree(used, area, gb(store.diskFree)) : t.machines.filesUsedOf(used, area);
  return [['room', t.machines.filesRoom, room], ['used', t.machines.filesUsed, <bdi>{taken}</bdi>]];
}

/* The Company use block: what its owner lets the company use the machine for, then the room for the company's files. */
function CompanyUseBlock({ row, me, editable, controls }: { row: MachineRow; me: Me; editable: boolean; controls: MachineControls }) {
  const t = useT();
  const { language } = useLanguage();
  const m = row.source;
  const store = row.fileStore;
  if (!m && !store) return null;
  const rows = [
    ...(m ? useRows(t, m, editable, controls) : []),
    ...(store ? filesRows(t, language, row, store, store.id === m?.id ? editable : me.person.isOwner, controls) : []),
  ];
  return (
    <Block title={t.machines.companyUse}>
      <Rows rows={rows} />
      {row.lendsTests === false && <Warning>{t.machines.offChecksNote}</Warning>}
    </Block>
  );
}

/* The departments the machine works for: the files of their tasks are kept on it first, and their employees' turns go to
   their plans' nodes on it. Its owner, or someone who sees the whole company, ticks the ones they have themselves; a tick
   whose department the machine's owner does not have counts for nothing, and says so. */
function MachineDepartments({ machine, editable, controls }: { machine: MachineView; editable: boolean; controls: MachineControls }) {
  const t = useT();
  const ticked = machine.departments;
  const idle = machine.departmentsIdle ?? [];
  if (!editable || !ticked || controls.departments.length === 0) return null;
  const toggle = (id: string, on: boolean) => controls.setDepartments(machine, on ? [...ticked, id] : ticked.filter(one => one !== id));
  return (
    <Block title={t.machines.departments}>
      <ul className="cb-checks">
        {controls.departments.map(d => (
          <li key={d.id}>
            <label className="lend">
              <TickBox aria-label={t.machines.departmentLabel(machine.hostname, deptLabel(t, d))} checked={ticked.includes(d.id)} onChange={e => toggle(d.id, e.target.checked)} />
              <span aria-hidden="true">{deptLabel(t, d)}</span>
            </label>
            {ticked.includes(d.id) && idle.includes(d.id) && <p className="muted">{t.machines.departmentIdle(deptLabel(t, d))}</p>}
          </li>
        ))}
      </ul>
      <p className="cb-note">{t.machines.departmentsNote}</p>
    </Block>
  );
}

/* The departments with employees that no machine works for, for someone who sees the whole company. */
function WithoutMachine({ departments }: { departments: MachineDepartment[] }) {
  const t = useT();
  if (departments.length === 0) return null;
  return <p className="alert" role="status">{t.machines.withoutMachine(departments.length, departments.map(d => deptLabel(t, d)).join(', '))}</p>;
}

/* The command that starts a plan on the machine, under the card whatever its tab, until it is run or called off. */
function AddCommand({ machine, shown, controls }: { machine: MachineView; shown: ActiveCommand; controls: MachineControls }) {
  const t = useT();
  return (
    <div className="add-plan">
      <CommandBox command={shown.command} run={t.machines.runOn(machine.hostname)} />
      {!machine.online && <Waits words={t.machines.planRunsOnline} />}
      <CommandLifetime expiresAt={shown.expiresAt} />
      <div className="entry-actions"><button className="btn ghost" type="button" onClick={() => controls.cancelAdd(machine.id, shown.id)}>{t.subs.cancelCommand}</button></div>
    </div>
  );
}

/* What a button does on a machine that is not connected, said beside it, so a press there does not go without a word
   (#2249). It is no problem of the card, so it is not drawn as one. */
function Waits({ words }: { words: string }) {
  return <p className="cb-note" role="status">{words}</p>;
}

/* Which of the person's plans should run on the machine too, asked in the Plans block. */
function PlanAsk({ machine, addable, controls }: { machine: MachineView; addable: SubView[]; controls: MachineControls }) {
  const t = useT();
  return (
    <>
      <div className="ask">
        <span>{t.machines.addPlanAsk(machine.hostname)}</span>
        {addable.map(s => <button key={s.id} className="btn small" type="button" aria-label={t.machines.addPlanTo(subName(t, s), machine.hostname)} onClick={() => controls.addPlan(machine, s)}>{subName(t, s)}</button>)}
        <button className="btn small ghost" type="button" onClick={() => controls.setPicking(null)}>{t.common.cancel}</button>
      </div>
      {!machine.online && <Waits words={t.machines.planRunsOnline} />}
    </>
  );
}

/* The Plans tab: the plans on the machine as the rows of one block, with Add my plan in its title while the person has one
   to add and no command stands open. */
function PlansPanel({ row, subs, addable, busy, personId, controls }: { row: MachineRow; subs: SubView[]; addable: SubView[]; busy: boolean; personId: string; controls: MachineControls }) {
  const t = useT();
  const now = useNow();
  const m = row.source;
  const picking = Boolean(m) && controls.picking === row.id;
  const add = m && !busy && addable.length > 0
    ? <button className="act" type="button" aria-label={t.machines.addPlanLabel(m.hostname)} onClick={() => controls.setPicking(m.id)}>{t.machines.addPlan}</button>
    : undefined;
  return (
    <Blocks>
      <Block wide title={t.cards.plansOn} actions={add}>
        {row.plans.length
          ? <Rows rows={plansOf(t, row, subs, now, busy ? null : personId, controls)} />
          : <p className="cb-note cb-row">{t.cards.noPlans}</p>}
        {picking && <PlanAsk machine={m!} addable={addable} controls={controls} />}
        <RestoreAsk row={row} subs={subs} controls={controls} />
      </Block>
    </Blocks>
  );
}

/* The plans' rows of the machine; personId: the person who may install a plan of theirs there again, none while a command
   or a question stands open. */
function plansOf(t: Messages, row: MachineRow, subs: SubView[], now: number, personId: string | null, controls: MachineControls): Row[] {
  return row.plans.map(plan => {
    const sub = subs.find(s => s.id === plan.id);
    return planRowOf(t, row, plan, sub, now, personId !== null && restorable(row.source, plan, sub, personId, row.online) ? controls : null);
  });
}

/* The key of the question whether to install a plan's node on a machine again. */
const restoreKey = (machineId: string, planId: string): string => `restore:${machineId}:${planId}`;

/* A personal plan of the person's own whose node on their own machine is not connected: its install there may be lost,
   and the person may install it there again (#2403). */
function restorable(m: MachineView | null, plan: RowPlan, sub: SubView | undefined, personId: string, online: boolean): boolean {
  if (!m || m.owner.id !== personId || !sub || sub.kind !== 'personal' || sub.owner.id !== personId) return false;
  return !(online && plan.online);
}

/* A plan's row, with Install again beside its state while the person may install it on this machine again. */
function planRowOf(t: Messages, row: MachineRow, plan: RowPlan, sub: SubView | undefined, now: number, controls: MachineControls | null): Row {
  const [key, label, value] = planRow(t, plan, sub, row.online, now);
  if (!controls || !row.source) return [key, label, value];
  const m = row.source;
  const name = sub ? subName(t, sub) : PROVIDER_NAMES[plan.provider];
  return [key, label, <>{value}<button className="act" type="button" aria-label={t.machines.restorePlanLabel(name, m.hostname)} onClick={() => controls.setConfirm(restoreKey(m.id, plan.id))}>{t.machines.restorePlan}</button></>];
}

/* Asked before a plan's node is installed again: the press ends the node's old key at once. */
function RestoreAsk({ row, subs, controls }: { row: MachineRow; subs: SubView[]; controls: MachineControls }) {
  const t = useT();
  const m = row.source;
  const plan = m ? row.plans.find(one => controls.confirm === restoreKey(m.id, one.id)) : undefined;
  if (!m || !plan) return null;
  const sub = subs.find(s => s.id === plan.id);
  const name = sub ? subName(t, sub) : PROVIDER_NAMES[plan.provider];
  return <Ask text={t.machines.restorePlanAsk(name, m.hostname)} yes={t.machines.restorePlan} onYes={() => controls.restorePlan(m, plan.id)} onNo={() => controls.setConfirm(null)} />;
}

/* The command that brings the company's core to a machine joined before machines had one. */
function CoreCommand({ machine, shown, controls }: { machine: MachineView; shown: ActiveCommand; controls: MachineControls }) {
  const t = useT();
  return (
    <div className="add-plan">
      <CommandBox command={shown.command} trust={t.machines.trust} run={t.machines.coreRun(machine.hostname)} />
      <CommandLifetime expiresAt={shown.expiresAt} />
      <div className="entry-actions"><button className="btn ghost" type="button" onClick={() => controls.cancelCore(machine.id, shown.id)}>{t.subs.cancelCommand}</button></div>
    </div>
  );
}

/* A machine that ran Claude keeps a sign-in of Claude's own, which a Disconnect here cannot end. */
const disconnectQuestion = (t: Messages, m: MachineView): string =>
  m.plans.some(plan => plan.provider === 'claude') ? `${t.machines.disconnectAsk(m.hostname)} ${t.machines.disconnectClaude}` : t.machines.disconnectAsk(m.hostname);

/* What the owner can do with the machine: bring the core while no command stands open, and disconnect it, last. The
   machine the company was installed on is no computer someone joined: it is not disconnected. Adding a plan stands in
   the Plans tab. */
type OwnerAction = { key: string; text: string; label?: string; danger?: boolean; run: () => unknown };

function ownerActions(t: Messages, m: MachineView, editable: boolean, busy: boolean, controls: MachineControls): OwnerAction[] {
  const free: OwnerAction[] = busy || !m.needsCore ? [] : [{ key: 'core', text: t.machines.makeCore(m.hostname), run: () => controls.makeCore(m) }];
  return editable && !m.serverInstall ? [...free, { key: 'off', text: t.machines.disconnect, label: t.machines.disconnectLabel(m.hostname), danger: true, run: () => controls.setConfirm(m.id) }] : free;
}

const actionButtons = (actions: OwnerAction[]) =>
  actions.length ? actions.map(action => <button key={action.key} className={action.danger ? 'act danger' : 'act'} type="button" aria-label={action.label} onClick={action.run}>{action.text}</button>) : undefined;

/* Whose machine it is and what system it runs, where the company opens on it, and the build of its nodes while it is not
   the server's. */
function machineFacts(t: Messages, row: MachineRow): Row[] {
  const m = row.source;
  const rows: (Row | false)[] = [
    Boolean(m) && ['owner', t.machines.owner, m!.owner.name],
    Boolean(m) && ['system', t.machines.system, `${SYSTEMS[m!.os] ?? m!.os}, ${m!.arch}`],
    Boolean(row.openAt) && ['open', t.machines.openHere, <bdi dir="ltr">{`localhost:${row.openAt}`}</bdi>],
    Boolean(row.otherBuild) && ['build', t.machines.build, <span className="cb-warn">{t.machines.buildNote(...builds(t, row.otherBuild!))}</span>],
  ];
  return rows.filter((one): one is Row => Boolean(one));
}

/* The first block of the Settings tab: the machine's facts and what its owner can do with it, the question before
   Disconnect under the facts. */
function MachineBlock({ row, editable, busy, controls }: { row: MachineRow; editable: boolean; busy: boolean; controls: MachineControls }) {
  const t = useT();
  const m = row.source;
  const facts = machineFacts(t, row);
  const actions = m ? ownerActions(t, m, editable, busy, controls) : [];
  if (!facts.length && !actions.length) return null;
  return (
    <Block title={t.tables.machine} actions={actionButtons(actions)}>
      <Rows rows={facts} />
      {m && controls.confirm === m.id && <Ask text={disconnectQuestion(t, m)} yes={t.machines.yesDisconnect} onYes={() => controls.disconnect(m)} onNo={() => controls.setConfirm(null)} />}
    </Block>
  );
}

/* Why a machine cannot take the server, in the words of its card. */
function unfitText(t: Messages, unfit: Unfit, host: string): string {
  const u = t.machines.priority.unfit;
  switch (unfit.why) {
    case 'phone': return u.phone;
    case 'no_core': return u.noCore(host);
    case 'scope': return u.scope(unfit.person, unfit.departments);
    case 'no_link': return u.noLink;
  }
}

/* The words for why a machine stands where it does, from the key the ranking stored: a line of its own, or how often
   the machine is online with its strongest or weakest part. A key of a newer server says nothing. */
function whyText(t: Messages, why: string | null): string | null {
  const p = t.machines.priority;
  if (why === null) return null;
  if (why === 'server') return t.cards.serverHere;
  const lines: Record<string, string> = p.why;
  if (lines[why]) return lines[why];
  const [online, part] = why.split('.');
  const often = (p.online as Record<string, string>)[online ?? ''];
  const what = (p.part as Record<string, string>)[part ?? ''];
  return often && what ? p.both(often, what) : often ?? null;
}

const SAVING_LINES = {
  dump: 'savingDump',
  seal: 'savingSeal',
  server: 'savingServer',
  send: 'savingSend',
  retry: 'savingRetry',
} as const;

function savingLineText(c: Messages['machines']['copy'], language: Language, copy: Extract<NonNullable<DataView['copy']>, { line: 'saving' }>): string {
  return copy.waiting ? c[SAVING_LINES[copy.waiting]](clock(language, copy.since ?? null)) : c.saving;
}

const STATIC_STOPPED_KEYS = {
  disk_full: 'stoppedDiskFull',
  setup: 'stoppedSetup',
  path_slow: 'stoppedPathSlow',
  path_late: 'stoppedPathLate',
} as const;

function stoppedCopyText(c: Messages['machines']['copy'], language: Language, copy: Extract<NonNullable<DataView['copy']>, { line: 'stopped' }>): string {
  const since = copy.since ? clock(language, copy.since) : null;
  if (copy.why === 'gave_up') return c.stoppedGaveUp(copy.attempts ?? 0, since);
  if (copy.why === 'state') return c.stoppedState(since);
  return copy.why ? c[STATIC_STOPPED_KEYS[copy.why]] : c.stopped;
}

function copyText(t: Messages, language: Language, copy: NonNullable<DataView['copy']>): string {
  const c = t.machines.copy;
  switch (copy.line) {
    case 'making': return c.making(copy.progress);
    case 'remaking': return c.remaking(copy.progress);
    case 'saving': return savingLineText(c, language, copy);
    case 'ready': return c.upToDate;
    case 'catching_up': return c.catchingUp;
    case 'behind': return c.behind(copy.minutes);
    case 'asleep': return c.asleep(clock(language, copy.since));
    case 'stopped': return stoppedCopyText(c, language, copy);
  }
}

type Mode = 'auto' | 'manual' | 'out';

/* The CEO's choice for one machine: left to Hornhoof, a place by hand, or kept from the server. By hand keeps the
   machine at its number, or after the last one when it comes back from out; the list under it gives the places there
   are. While a choice is sent nothing else can be pressed, and a refusal is said under the choices. */
function PriorityChoice({ row, data, last, refresh }: { row: MachineRow; data: DataView; last: number; refresh: () => Promise<void> }) {
  const t = useT();
  const p = t.machines.priority;
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const mode: Mode = data.pin === 'none' ? 'out' : data.pin !== null ? 'manual' : 'auto';
  const send = async (pin: DataView['pin']) => {
    setBusy(true);
    setFailure(null);
    try {
      await api.put(`/api/machines/${row.id}/priority`, { pin });
      await refresh();
    } catch (err) {
      setFailure(err);
    } finally {
      setBusy(false);
    }
  };
  const pins: Record<Mode, DataView['pin']> = { auto: null, manual: data.number ?? last + 1, out: 'none' };
  const modes: [Mode, string][] = [['auto', p.auto], ['manual', p.manual], ['out', p.out]];
  const places = Array.from({ length: Math.max(last, data.number ?? 0) - 1 }, (_, at) => at + 2);
  return <>
    <span className="pmode" role="radiogroup" aria-label={p.order}>
      {modes.map(([value, text]) => (
        <label key={value} className="pm-opt">
          <input type="radio" name={`pmode-${row.id}`} checked={mode === value} disabled={busy} onChange={() => void send(pins[value])} />
          <span>{text}</span>
        </label>
      ))}
      {mode === 'manual' && data.number !== null && (
        <span className="cb-select cb-place">
          <select aria-label={p.pinLabel(row.hostname)} value={data.number} disabled={busy} onChange={e => void send(Number(e.target.value))}>
            {places.map(place => <option key={place} value={place}>{place}</option>)}
          </select>
        </span>
      )}
    </span>
    {failure !== null && <p className="alert" role="alert">{failure instanceof ApiFailure && failure.reason === 'only_copy' ? p.onlyCopy(row.hostname) : errorText(t, failure)}</p>}
  </>;
}

/* What the server says of moving it to another machine, and whether this person may ask for that. */
type Moving = { move: MoveView | null; canMove: boolean };

/* The question a move asks and the answers to it, the focus on the first; Cancel gives the focus back to the button that
   asked. */
function useMoveQuestion() {
  const [asking, setAsking] = useState(false);
  const hereButton = useRef<HTMLButtonElement>(null);
  const yesButton = useRef<HTMLButtonElement>(null);
  const backToButton = useRef(false);
  useEffect(() => {
    if (asking) yesButton.current?.focus();
    else if (backToButton.current) hereButton.current?.focus();
    backToButton.current = false;
  }, [asking]);
  return { asking, setAsking, hereButton, yesButton, goBack: () => { backToButton.current = true; setAsking(false); } };
}

/* What the machine asked to take the server says of the move, and what the machine the server last moved from says once
   its copy is up to date again, whoever reads the card. */
function moveLines(t: Messages, language: Language, row: MachineRow, data: DataView, target: MoveView | null): string[] {
  const words = t.machines.move;
  const said = target
    ? target.state === 'preparing' ? words.waiting(row.hostname, target.progress)
      : target.state === 'switching' ? words.switching(row.hostname)
        : words.failed(target.leader, words.reason[target.reason ?? 'no_answer'](row.hostname))
    : null;
  const until = data.led ? clock(language, data.led.until) : null;
  return [until ? words.led(row.hostname, until) : null, said].filter((line): line is string => line !== null);
}

/* Whether the CEO may ask this machine to take the server now: it has a place after the first, no move to it runs, and
   the server is not switching. */
function mayOffer(data: DataView, moving: Moving, target: MoveView | null): boolean {
  const mayTake = data.number !== null && data.number >= 2 && data.pin !== 'none';
  return moving.canMove && mayTake && moving.move?.state !== 'switching' && (!target || target.state === 'failed');
}

/* What was sent of the move: nothing can be pressed while its answer is on the way, a refusal is kept to say, and the
   machines are read again once it is accepted. */
function useSending(accepted: () => void, refresh: () => Promise<void>) {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const send = async (call: () => Promise<unknown>) => {
    setBusy(true);
    setFailure(null);
    try {
      await call();
      accepted();
      await refresh();
    } catch (err) {
      setFailure(err);
    } finally {
      setBusy(false);
    }
  };
  return { busy, failure, send, forget: () => setFailure(null) };
}

/* A move as the card shows it: target, the move asked of this machine; offered, whether the CEO may ask for one now. */
type ShownMove = { row: MachineRow; data: DataView; target: MoveView | null; offered: boolean; canMove: boolean; question: ReturnType<typeof useMoveQuestion>; sending: ReturnType<typeof useSending> };

/* The button of the Server block's title: calling the move off while the copy is made, else asking this machine to take
   the server while that may be asked and the question is not already open. */
function moveButton(t: Messages, { row, target, offered, canMove, question, sending }: ShownMove): ReactNode {
  const words = t.machines.move;
  if (target?.state === 'preparing' && canMove) return <button className="act" type="button" disabled={sending.busy} onClick={() => void sending.send(() => api.del(`/api/machines/${row.id}/move`))}>{words.stop}</button>;
  return offered && !question.asking ? <button ref={question.hereButton} className="act" type="button" onClick={() => question.setAsking(true)}>{words.here}</button> : undefined;
}

/* The question whether this machine takes the server, with its two answers. */
function MoveAsk({ row, question, sending }: ShownMove) {
  const t = useT();
  const words = t.machines.move;
  const ask = words.ask(row.hostname);
  return (
    <div className="ask">
      <span className="entry-main">{ask}</span>
      <div className="entry-actions" role="group" aria-label={ask}>
        <button ref={question.yesButton} className="btn" type="button" disabled={sending.busy} onClick={() => void sending.send(() => api.post(`/api/machines/${row.id}/move`))}>{words.yes}</button>
        <button className="btn ghost" type="button" disabled={sending.busy} onClick={() => { sending.forget(); question.goBack(); }}>{words.cancel}</button>
      </div>
    </div>
  );
}

/* What the block says of the move, the question while it is open, and why the last answer was refused. */
function MoveWords(move: ShownMove) {
  const t = useT();
  const { language } = useLanguage();
  const { row, data, target, offered, question, sending } = move;
  const asking = offered && question.asking;
  /* A move asked of a machine that is not connected waits for it, a day at the most. */
  const waits = !row.online && (asking || target?.state === 'preparing');
  return <>
    {moveLines(t, language, row, data, target).map(line => <p key={line} className="cb-line">{line}</p>)}
    {waits && <Waits words={t.machines.moveRunsOnline} />}
    {asking && <MoveAsk {...move} />}
    {sending.failure !== null && <p className="alert" role="alert">{errorText(t, sending.failure)}</p>}
  </>;
}

/* The move of the server, on a machine's card: the button of the Server block's title and what its body says and asks. On
   the machine asked to take it, everyone who sees the part reads how far the move is: its copy being made, the server
   moving, or why it stayed. The CEO may call a move off while the copy is made, and may ask a machine that has a number
   to take the server: the question stands in the block. While an answer is sent nothing can be pressed, and a refusal is
   said under the words. data: none where the card offers no move. */
function useMove(row: MachineRow, data: DataView | null, moving: Moving, refresh: () => Promise<void>) {
  const t = useT();
  const question = useMoveQuestion();
  const sending = useSending(() => question.setAsking(false), refresh);
  if (!data) return { action: undefined, body: null };
  const target = moving.move?.machine === row.id ? moving.move : null;
  const move = { row, data, target, offered: mayOffer(data, moving, target), canMove: moving.canMove, question, sending };
  return { action: moveButton(t, move), body: <MoveWords {...move} /> };
}

/* The CEO's button to make a copy again on a machine whose keeper gave its copy up. */
function RetryCopy({ row, refresh }: { row: MachineRow; refresh: () => Promise<void> }) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const retry = async () => {
    setBusy(true);
    setFailure(null);
    try {
      await api.post(`/api/machines/${row.id}/copy/retry`);
      await refresh();
    } catch (err) {
      setFailure(err);
    } finally {
      setBusy(false);
    }
  };
  return <>
    <button className="act cb-end" type="button" disabled={busy} onClick={() => void retry()}>{t.machines.copy.retryCopy}</button>
    {failure !== null && <p className="alert" role="alert">{errorText(t, failure)}</p>}
  </>;
}

/* What the server order shows on a card: the number of the machine the server runs on; for the CEO's order, a machine
   that cannot take the server and why, one with a place or kept out, or one the server was asked to move to; nothing
   for a machine with no place. */
type Order = { shown: boolean; last: number; moving: Moving };
type PriorityKind = 'server' | 'unfit' | 'placed' | 'asked' | null;

function priorityKind(row: MachineRow, order: Order): PriorityKind {
  if (!order.shown) return row.source && row.server ? 'server' : null;
  if (placeOf(row) === 1) return 'server';
  return row.data ? placedKind(row.data, order.moving.move?.machine === row.id) : null;
}

function placedKind(data: DataView, asked: boolean): PriorityKind {
  if (data.unfit) return 'unfit';
  if (data.number !== null || data.pin === 'none') return 'placed';
  return asked ? 'asked' : null;
}

/* How the machine's copy of the company's data does, and when it stopped holding the data: in the CEO's order only,
   and not on the machine the server runs on, whose data is the company's own. */
function copyLines(t: Messages, language: Language, row: MachineRow, order: Order): string[] {
  const data = row.data;
  if (!order.shown || !data) return [];
  return [
    data.copy && placeOf(row) !== 1 ? copyText(t, language, data.copy) : null,
    data.slowPath ? t.machines.copy.noTakeoverSlow : null,
    data.leftAt ? t.machines.copy.left(new Date(data.leftAt).toLocaleDateString(language)) : null,
    data.upload ? unloadedLine(t, language, data.upload) : null,
  ].filter((line): line is string => line !== null);
}

/* Why the company server could not load what the machine gave back, and since when. */
function unloadedLine(t: Messages, language: Language, upload: NonNullable<DataView['upload']>): string {
  return t.machines.copy.unloaded(t.machines.unloadedWhy[upload.why] ?? t.machines.unloadedWhy.other, clock(language, upload.since) ?? '');
}

/* The machine's place in the server order in a row: its number and why it has it, or a dash and why it has none; the
   server's machine is first. */
function placeValue(t: Messages, row: MachineRow, kind: 'server' | 'unfit' | 'placed'): ReactNode {
  if (kind === 'server') return <><span className="pn one">1</span><span>{t.cards.serverHere}</span></>;
  const data = row.data!;
  const p = t.machines.priority;
  if (kind === 'unfit') return <><span className="pdash" aria-hidden="true" /><span>{p.unfit.lead(unfitText(t, data.unfit!, row.hostname))}</span></>;
  const out = data.pin === 'none';
  return <>{out ? <span className="pdash" aria-hidden="true" /> : <span className="pn">{data.number}</span>}<span>{out ? p.why.out : whyText(t, data.why)}</span></>;
}

/* The line on how the order passes the server on, under the places it explains. */
const orderLine = (kind: PriorityKind, order: Order) => kind === 'placed' || (kind === 'server' && order.shown);

type ServerProps = { row: MachineRow; me: Me; order: Order; refresh: () => Promise<void> };

/* How the machine's copy of the data does, with the CEO's button to make it again where its keeper gave it up or could not read copy-state.json. */
function copyValue({ row, me, refresh }: Omit<ServerProps, 'order'>, lines: string[]): ReactNode {
  const copy = row.data?.copy;
  const canRetry = copy?.line === 'stopped' && (copy.why === 'gave_up' || copy.why === 'state');
  return <>
    <span className="cb-stack">{lines.map(line => <span key={line}>{line}</span>)}</span>
    {me.person.isOwner && canRetry && <RetryCopy row={row} refresh={refresh} />}
  </>;
}

/* Number 1 is wherever the server runs, and moves only with the server: nothing to choose or move there. */
const movable = (row: MachineRow, kind: PriorityKind): DataView | null => (kind && kind !== 'server' ? row.data ?? null : null);

type ServerFactsProps = ServerProps & { place: 'server' | 'unfit' | 'placed' | null; copy: string[] };

/* The machine's place in the order and its copy of the data, beside the CEO's choice of the order. */
function ServerFacts({ row, me, order, refresh, place, copy }: ServerFactsProps) {
  const t = useT();
  return (
    <Halves late>
      <Rows rows={[
        place && ['priority', t.cards.priority, placeValue(t, row, place)],
        copy.length > 0 && ['copy', t.cards.copyPart, copyValue({ row, me, refresh }, copy)],
      ]} />
      {place === 'placed' && me.person.isOwner && <Rows rows={[['order', t.machines.priority.order, <PriorityChoice row={row} data={row.data!} last={order.last} refresh={refresh} />]]} />}
    </Halves>
  );
}

/* The wide block of the Settings tab: what the machine is for the company's server, its place in the order and its copy
   of the data beside the CEO's choice of the order, and the move of the server in the title. A machine with no part in
   either has no such block. */
function ServerBlock(props: ServerProps) {
  const t = useT();
  const { language } = useLanguage();
  const { row, order, refresh } = props;
  const kind = priorityKind(row, order);
  const copy = copyLines(t, language, row, order);
  const move = useMove(row, movable(row, kind), order.moving, refresh);
  if (!kind && !copy.length) return null;
  const place = kind === 'asked' ? null : kind;
  return (
    <Block wide title={t.cards.serverBlock} actions={move.action}>
      <ServerFacts {...props} place={place} copy={copy} />
      {orderLine(kind, order) && <p className="cb-note">{t.machines.priority.line}</p>}
      {move.body}
    </Block>
  );
}

function oldDbSizeText(w: Messages['machines']['oldDatabases'], language: Language, bytes: number): string {
  if (bytes >= 1_000_000_000) return w.sizeGb(diskGigabytes(language, bytes));
  const mb = new Intl.NumberFormat(language, { maximumFractionDigits: 1 }).format(bytes / (1024 * 1024));
  return w.sizeMb(mb);
}

function wrappedControlIndex(index: number, count: number, shiftKey: boolean): number | null {
  if (shiftKey) return index <= 0 ? count - 1 : null;
  return index < 0 || index === count - 1 ? 0 : null;
}

function cycleModalFocus(e: ReactKeyboardEvent<HTMLDivElement>, root: HTMLDivElement | null) {
  if (e.key !== 'Tab' || !root) return;
  const controls = [...root.querySelectorAll<HTMLElement>('input:not(:disabled), button:not(:disabled)')];
  const next = controls.length ? wrappedControlIndex(controls.indexOf(document.activeElement as HTMLElement), controls.length, e.shiftKey) : null;
  if (next !== null) {
    e.preventDefault();
    controls[next]!.focus();
  }
}

function useModalEscape(busy: boolean, onClose: () => void) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!busy && takeEscape(event)) onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [busy, onClose]);
}

function DropConfirmField({
  label,
  problem,
  value,
  disabled,
  inputRef,
  onChange,
  onSubmit,
}: {
  label: string;
  problem: string | undefined;
  value: string;
  disabled: boolean;
  inputRef: RefObject<HTMLInputElement | null>;
  onChange: (next: string) => void;
  onSubmit: () => void;
}) {
  return (
    <Field label={label} problem={problem}>
      {props => (
        <input
          {...props}
          ref={inputRef}
          type="text"
          autoComplete="off"
          spellCheck={false}
          value={value}
          disabled={disabled}
          onChange={e => onChange(e.target.value)}
          onKeyDown={e => {
            if (e.key === 'Enter') {
              e.preventDefault();
              onSubmit();
            }
          }}
        />
      )}
    </Field>
  );
}

function useDropOldDatabaseForm(machineId: string, dbName: string, onClose: () => void, refresh: () => Promise<void>) {
  const inputRef = useRef<HTMLInputElement>(null);
  const [typed, setTyped] = useState('');
  const [mismatch, setMismatch] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);

  const confirmDrop = async () => {
    setBusy(true);
    setFailure(null);
    try {
      await api.post(`/api/machines/${machineId}/old-databases/drop`, { name: dbName });
      onClose();
      await refresh();
    } catch (err) {
      setFailure(err);
    } finally {
      setBusy(false);
    }
  };

  const submit = () => {
    if (busy) return;
    if (typed.trim() !== dbName) {
      setMismatch(true);
      inputRef.current?.focus();
      return;
    }
    void confirmDrop();
  };

  const change = (next: string) => {
    setTyped(next);
    setMismatch(false);
  };

  return { inputRef, typed, mismatch, busy, failure, submit, change };
}

function DropOldDatabaseModal({
  machineId,
  hostname,
  target,
  onClose,
  refresh,
}: {
  machineId: string;
  hostname: string;
  target: OldDatabaseView;
  onClose: () => void;
  refresh: () => Promise<void>;
}) {
  const t = useT();
  const w = t.machines.oldDatabases;
  const titleId = useId();
  const descId = useId();
  const boxRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const form = useDropOldDatabaseForm(machineId, target.name, onClose, refresh);

  /* #29: destructive confirmation focuses Cancel first. */
  useLayoutEffect(() => {
    cancelRef.current?.focus();
  }, [target.name]);
  useModalEscape(form.busy, onClose);

  return createPortal(
    <div className="dialog-back" onPointerDown={e => !form.busy && e.target === e.currentTarget && onClose()}>
      <div
        ref={boxRef}
        tabIndex={-1}
        className="dialog disk-cleanup-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={descId}
        onKeyDown={e => cycleModalFocus(e, boxRef.current)}
      >
        <h2 id={titleId}>{w.askTitle(target.name)}</h2>
        <p id={descId} className="disk-irreversible">{w.loss(target.name, hostname)}</p>
        <DropConfirmField
          label={w.confirmField(target.name)}
          problem={form.mismatch ? w.mismatch(target.name) : undefined}
          value={form.typed}
          disabled={form.busy}
          inputRef={form.inputRef}
          onChange={form.change}
          onSubmit={form.submit}
        />
        {form.failure !== null && <p className="alert" role="alert">{errorText(t, form.failure)}</p>}
        <div className="disk-dialog-acts">
          <button className="btn danger" type="button" disabled={form.busy} onClick={form.submit}>
            {form.busy ? w.deleting : w.confirmAction}
          </button>
          <button ref={cancelRef} className="btn ghost" type="button" disabled={form.busy} onClick={onClose}>
            {w.cancel}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

/* Kept hornhoof_old_<stamp> databases on this machine (#2411): name, size, when it appeared, why it stayed, and human-only
   confirmed permanent deletion for non-leading databases. */
function OldDatabasesBlock({ row, refresh }: { row: MachineRow; refresh: () => Promise<void> }) {
  const t = useT();
  const { language } = useLanguage();
  const w = t.machines.oldDatabases;
  const list = row.oldDatabases;
  const [asking, setAsking] = useState<OldDatabaseView | null>(null);
  const openerRef = useRef<HTMLButtonElement | null>(null);
  if (!list?.length) return null;
  const canDrop = row.canDropOldDatabases === true;
  const close = () => {
    setAsking(null);
    openerRef.current?.focus();
  };
  const rows: Row[] = list.map(db => {
    const when = new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(db.createdAt));
    return [
      db.name,
      <bdi>{db.name}</bdi>,
      <>
        <span className="cb-stack">
          <span><bdi>{oldDbSizeText(w, language, db.bytes)}</bdi> · {w.since(when)}</span>
          <span className="muted">{w.why[db.why]}</span>
        </span>
        {canDrop && db.why !== 'led' && (
          <button
            className="act danger cb-end"
            type="button"
            aria-label={w.deleteLabel(db.name)}
            onClick={e => {
              openerRef.current = e.currentTarget;
              setAsking(db);
            }}
          >
            {w.deleteAction}
          </button>
        )}
      </>,
    ];
  });
  return (
    <>
      <Block wide title={w.title}>
        <p className="cb-note">{w.note}</p>
        <Rows rows={rows} />
      </Block>
      {asking && <DropOldDatabaseModal machineId={row.id} hostname={row.hostname} target={asking} onClose={close} refresh={refresh} />}
    </>
  );
}

/* Who holds the company, under the tab's intro: the leader, the machines that keep a copy and the one that takes over,
   none over a path too slow for that, and since when only the leader holds the changes. */
function CopiesLine({ copies }: { copies: CopiesView }) {
  const t = useT();
  const { language } = useLanguage();
  const c = t.machines.copy;
  const names = copies.copies.map(copy => copy.hostname);
  if (names.length === 0) return null;
  const next = (copies.copies.find(copy => copy.sync) ?? copies.copies.find(copy => !copy.slowPath))?.hostname;
  const all = new Intl.ListFormat(language, { type: 'conjunction' }).format(names);
  const since = clock(language, copies.onlySince);
  return <>
    <p className="muted">{next === undefined ? c.noneByItself(copies.leader, all) : names.length === 1 ? c.one(copies.leader, next) : c.many(copies.leader, all, next)}</p>
    {since && <p className="muted">{c.onlySince(copies.leader, since)}</p>}
  </>;
}

/* What is wrong with the machine's nodes themselves: one not back from an update, their browser, or their checks. */
const nodeTrouble = (row: MachineRow) => Boolean(row.notBack || row.browserError || row.checkError);

const diskTrouble = (row: MachineRow) => Boolean((row.online && row.load?.disk?.low) || diskAdmissionTrouble(row));

/* Whether Resources has something to say: a low disk, a node's trouble, short memory or a node the network refused. */
const turnOrMemoryTrouble = (row: MachineRow): boolean => Boolean(onlineThrottle(row) || row.load?.memoryShort);

function resourceTrouble(row: MachineRow): boolean {
  return Boolean(diskTrouble(row) || nodeTrouble(row) || turnOrMemoryTrouble(row) || row.refusedBy.length > 0);
}

/* Where a card's problems are said in words, so the tab that holds them carries a mark as the head carries a badge: the
   disk, a node not back, the browser, paused checks, memory and the network under Resources; checks taken off and another build under
   Settings, beside the switch and the programs that set them right; no connection under Connection. */
function problemTabs(row: MachineRow): Set<MachineTab> {
  const marks: [MachineTab, boolean][] = [['resources', resourceTrouble(row)], ['settings', row.lendsTests === false || Boolean(row.otherBuild)], ['connections', !row.online]];
  return new Set(marks.filter(([, marked]) => marked).map(([tab]) => tab));
}

/* The tabs of a machine's card: the count of its employees while it is online, and a mark on a tab with a problem. The
   server's own card on no machine of the company has no connection to show. */
function machineTabs(t: Messages, row: MachineRow): CardTab<MachineTab>[] {
  const words = t.cards.tabs;
  const marked = problemTabs(row);
  const names: [MachineTab, string][] = [['people', words.employees], ['resources', words.resources], ['plans', words.plans], ['settings', words.settings], ...(row.source ? [['connections', words.connections] as [MachineTab, string]] : [])];
  return names.map(([key, name]) => ({ key, name, mark: marked.has(key), ...(key === 'people' && row.online ? { count: row.running.agents.length } : {}) }));
}

/* The head of a machine's card: its name, whether it is online, its problems' marks and, while it is not, when it was
   last seen. */
function MachineTop({ row }: { row: MachineRow }) {
  const t = useT();
  const { language } = useLanguage();
  const line = row.drain ? <DrainLine drain={row.drain} /> : !row.online && lastSeen(t, language, row.lastSeenAt);
  return (
    <CardTop mark={<MachineMark />} name={row.hostname}>
      <span className={`status ${row.online ? 'ready' : 'offline'}`}>{row.online ? t.machines.online : t.machines.noConnection}</span>
      {row.server && <Leader />}<DrainMark drain={row.drain} /><OffChecks row={row} /><LowDisk row={row} /><OtherBuild row={row} /><NotBack row={row} /><BrowserIssue row={row} /><CheckIssue row={row} /><NoReport row={row} />
      {line && <span className="cv-seen">{line}</span>}
    </CardTop>
  );
}

type DetailsProps = { row: MachineRow; subs: SubView[]; me: Me; now: number; order: Order; controls: MachineControls };

/* A machine's card (#2223): its head, then its tabs, one open at a time. A command that adds a plan or brings the core
   stands under them until it is run or called off. */
function MachineDetails({ row, subs, me, now, order, controls }: DetailsProps) {
  const t = useT();
  const m = row.source;
  const mine = m?.owner.id === me.person.id;
  const editable = me.person.scopeKind === 'company' || mine;
  const addable = addablePlans(m, subs, me.person.id);
  const shown = liveCommand(controls.addCommands[row.id], now);
  const core = liveCommand(controls.coreCommands[row.id], now);
  const busy = Boolean(shown || controls.picking === row.id || core);
  const tabs = machineTabs(t, row);
  const wanted = controls.tabs[row.id] ?? 'people';
  const open = tabs.some(tab => tab.key === wanted) ? wanted : 'people';
  const panels: Record<MachineTab, () => ReactNode> = {
    people: () => <EmployeesPanel row={row} me={me} />,
    resources: () => <ResourcesPanel row={row} subs={subs} me={me} refresh={controls.refresh} />,
    plans: () => <PlansPanel row={row} subs={subs} addable={addable} busy={busy} personId={me.person.id} controls={controls} />,
    settings: () => (
      <Blocks>
        <MachineBlock row={row} editable={editable} busy={busy} controls={controls} />
        {row.access && <MachineAccessBlock view={row.access} onChanged={() => void controls.refresh()} />}
        <ProgramVersions id={row.id} online={row.programsOnline ?? row.online} programs={row.programs} canUpdate={editable} onUpdated={controls.refresh} />
        <CompanyUseBlock row={row} me={me} editable={editable} controls={controls} />
        {m && <MachineDepartments machine={m} editable={editable} controls={controls} />}
        <ServerBlock row={row} me={me} order={order} refresh={controls.refresh} />
        <OldDatabasesBlock row={row} refresh={controls.refresh} />
      </Blocks>
    ),
    connections: () => m && <Blocks><MachineConnections key={m.id} id={m.id} hostname={m.hostname} online={row.online} /></Blocks>,
  };
  return (
    <CardFrame label={row.hostname} accent={row.server} head={<MachineTop row={row} />}
      extra={m && (core ? <CoreCommand machine={m} shown={core} controls={controls} /> : shown && <AddCommand machine={m} shown={shown} controls={controls} />)}>
      <CardTabs label={t.cards.tabs.label(row.hostname)} tabs={tabs} open={open} onOpen={tab => controls.openTab(row.id, tab)} marked={t.cards.tabs.marked}>
        {panels[open]()}
      </CardTabs>
    </CardFrame>
  );
}

export function Machines({ me, selected, onSelect, onHome }: { me: Me } & CardRoute) {
  const t = useT();
  const { language } = useLanguage();
  const now = useNow();
  const certificateEnds = endingSoon(useLinkTls(me), now);
  const [machines, setMachines] = useState<MachineView[] | null>(null);
  const [builtin, setBuiltin] = useState<BuiltinView | null>(null);
  const [copies, setCopies] = useState<CopiesView | null>(null);
  const [departments, setDepartmentList] = useState<{ tickable: MachineDepartment[]; without: MachineDepartment[] }>({ tickable: [], without: [] });
  /* Whether this person sees the order the server passes on in. */
  const [priority, setPriority] = useState(false);
  const [moving, setMoving] = useState<Moving>({ move: null, canMove: false });
  const [subs, setSubs] = useState<SubView[]>([]);
  const [command, setCommand] = useState<ActiveCommand | null>(null);
  const [addCommands, setAddCommands] = useState<Record<string, ActiveCommand>>({});
  const [coreCommands, setCoreCommands] = useState<Record<string, ActiveCommand>>({});
  const [confirm, setConfirm] = useState<string | null>(null);
  const [picking, setPicking] = useState<string | null>(null);
  const [tabs, setTabs] = useState<Record<string, MachineTab>>({});
  const [failure, setFailure] = useState<unknown>(null);
  const [loadFailure, setLoadFailure] = useState<unknown>(null);
  const [askMachines] = useState(latestAnswers);
  const live = useRef(true);
  /* Each change the person makes to the shown commands counts here, so a look that began before it leaves them alone. */
  const commandChanges = useRef(0);
  const commandsChanged = () => {
    commandChanges.current += 1;
  };
  /* The departments ticked on cards, sent one change after another, and how many are still to go. */
  const departmentChanges = useRef<Promise<void>>(Promise.resolve());
  const departmentsToSend = useRef(0);

  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  const load = useCallback(async () => {
    const fresh = askMachines();
    try {
      const [hosts, list] = await Promise.all([
        api.get<{ machines: MachineView[]; builtin?: BuiltinView | null; copies?: CopiesView | null; priority?: boolean; move?: MoveView | null; canMove?: boolean; departments?: MachineDepartment[]; withoutMachine?: MachineDepartment[] }>('/api/machines'),
        api.get<{ subscriptions: SubView[] }>('/api/subscriptions'),
        loadMachineCommands(live, commandChanges, setCommand, setAddCommands, setCoreCommands),
      ]);
      if (!live.current || !fresh()) return;
      setMachines(hosts.machines);
      setBuiltin(hosts.builtin ?? null);
      setCopies(hosts.copies ?? null);
      setDepartmentList({ tickable: hosts.departments ?? [], without: hosts.withoutMachine ?? [] });
      setPriority(hosts.priority === true);
      setMoving({ move: hosts.move ?? null, canMove: hosts.canMove === true });
      setSubs(list.subscriptions);
      setLoadFailure(null);
    } catch (err) {
      if (live.current && fresh()) setLoadFailure(err);
    }
  }, [askMachines]);

  /* Machines come online, sign in and take work on their own, so the screen looks again every few seconds, and at once
     after a break, an update among them. */
  useEffect(() => {
    void load();
    return everyVisible(() => void load(), REFRESH_MS);
  }, [load]);
  /* The machines come into their held pool and table, which say why when they do not. */
  const machinesLoad = useLoad([{ data: machines, failure: loadFailure, load }]);
  const shown = doneOf(machines, machinesLoad);
  const heldMachines = useHeldRows('machines', shown ? shown.length : null) ?? HELD_MACHINES;
  useStream(m => {
    if (m.type === 'reconnected') void load();
  });

  async function run(action: () => Promise<void>) {
    setFailure(null);
    try {
      await action();
    } catch (err) {
      setFailure(err);
    }
  }

  const machineCommand = () =>
    run(async () => {
      const res = await api.post<{ id?: string; command: string; expiresAt?: string }>('/api/machines/command');
      commandsChanged();
      setCommand(toActiveCommand(res));
    });

  const cancelMachine = (id: string) =>
    run(async () => {
      await hideShownCommand(id);
      commandsChanged();
      setCommand(null);
    });

  const addPlan = (m: MachineView, sub: SubView) =>
    run(async () => {
      const res = await api.post<{ id?: string; command: string; expiresAt?: string }>(`/api/machines/${m.id}/plans`, { subscription: sub.id });
      setPicking(null);
      commandsChanged();
      setAddCommands(all => ({ ...all, [m.id]: toActiveCommand(res) }));
    });

  /* The owner puts the company's core on a machine of theirs that joined before machines had one. */
  const makeCore = (m: MachineView) =>
    run(async () => {
      const res = await api.post<{ id?: string; command: string; expiresAt?: string }>(`/api/machines/${m.id}/core`);
      commandsChanged();
      setCoreCommands(all => ({ ...all, [m.id]: toActiveCommand(res) }));
    });

  const cancelCore = (machineId: string, id: string) =>
    run(async () => {
      await hideShownCommand(id);
      commandsChanged();
      setCoreCommands(all => {
        const next = { ...all };
        delete next[machineId];
        return next;
      });
    });

  const restorePlan = (m: MachineView, planId: string) =>
    run(async () => {
      const res = await api.post<{ id?: string; command: string; expiresAt?: string }>(`/api/machines/${m.id}/plans/${planId}/restore`);
      setConfirm(null);
      commandsChanged();
      setAddCommands(all => ({ ...all, [m.id]: toActiveCommand(res) }));
    });

  const cancelAdd = (machineId: string, id: string) =>
    run(async () => {
      await hideShownCommand(id);
      commandsChanged();
      setAddCommands(all => {
        const next = { ...all };
        delete next[machineId];
        return next;
      });
    });

  const lend = (m: MachineView, lendsTests: boolean) =>
    run(async () => {
      await api.patch(`/api/machines/${m.id}`, { lendsTests });
      setMachines(list => list?.map(x => (x.id === m.id ? { ...x, lendsTests } : x)) ?? null);
    });

  const keepBackups = (m: MachineView, keepsBackups: boolean) =>
    run(async () => {
      await api.patch(`/api/machines/${m.id}`, { keepsBackups });
      setMachines(list => list?.map(x => (x.id === m.id ? { ...x, keepsBackups } : x)) ?? null);
    });

  /* The area is set on the row the card names, which for the computer the server runs on is the server's own; the list is
     read again, as the server says what the setting gives. */
  const setArea = (id: string, fileStoreLimitBytes: number | null) =>
    run(async () => {
      await api.patch(`/api/machines/${id}`, { fileStoreLimitBytes });
      await load();
    });

  /* The card shows the ticks at once, so a quick next tick adds to them; each change goes after the one before, and once the
     last is sent the list is read again, as the departments with no machine change with it. */
  const setDepartments = (m: MachineView, ids: string[]) => {
    setMachines(list => list?.map(x => (x.id === m.id ? { ...x, departments: ids } : x)) ?? null);
    departmentsToSend.current += 1;
    const send = () =>
      run(async () => {
        try {
          await api.patch(`/api/machines/${m.id}`, { departments: ids });
        } finally {
          departmentsToSend.current -= 1;
          if (departmentsToSend.current === 0) await load();
        }
      });
    departmentChanges.current = departmentChanges.current.then(send);
    return departmentChanges.current;
  };

  const disconnect = (m: MachineView) =>
    run(async () => {
      setConfirm(null);
      await api.post(`/api/machines/${m.id}/disconnect`);
      await load();
    });

  const openTab = (machineId: string, tab: MachineTab) => setTabs(all => ({ ...all, [machineId]: tab }));

  const pool = machinePool(machines ?? [], builtin);
  const activeCommand = liveCommand(command, now);
  const openIds = openCommandIds({ ...addCommands, ...coreCommands }, now);
  const rows = machineRows(machines ?? [], builtin, subs, t.machines.builtin);
  const columns = machineColumns(t, language, priority);
  const search: TableSearch<MachineRow> = { placeholder: t.tables.searchMachines, short: t.tables.searchMachinesShort, text: row => machineSearch(t, language, subs, row), count: t.tables.machineCount, room: 'machines' };
  if (unavailableFailure(loadFailure) || unavailableFailure(failure) || (selected && machines && !rows.some(row => row.id === selected))) return <RouteUnavailable onHome={onHome} />;

  return (
    <section className="people machines">
      <header className="people-head">
        <div>
          <h1>{t.machines.heading}</h1>
          <p className="muted">{t.machines.intro}</p>
        </div>
        {!activeCommand && (
          <div className="head-actions">
            <button className="btn" type="button" onClick={() => void machineCommand()}>{t.machines.connect}</button>
          </div>
        )}
      </header>

      {activeCommand && (
        <ActiveCommandPanel
          heading={t.machines.connectHeading}
          run={t.machines.runThis}
          note={t.machines.firewallNote}
          trust={t.machines.trust}
          shown={activeCommand}
          onCancel={() => void cancelMachine(activeCommand.id)}
        />
      )}
      <LoadFailure failure={machines ? loadFailure : null} />
      {failure !== null && <p className="alert" role="alert">{errorText(t, failure)}</p>}
      {certificateEnds && <CertificateWarning ends={certificateEnds} />}
      <WithoutMachine departments={departments.without} />
      <MachinesBody me={me} shown={shown} load={machinesLoad} builtin={builtin} pool={pool} copies={copies} held={heldMachines} columns={columns} search={search} table={(
        <SortTable
          rows={rows}
          selectedId={selected}
          onSelect={onSelect}
          columns={columns}
          name={row => row.hostname}
          openIds={openIds}
          initialSort={{ key: priority ? 'priority' : 'status', direction: 1 }}
          search={search}
          filters={machineFilters(t)}
          card={row => <MachineDetails row={row} subs={subs} me={me} now={now} order={{ shown: priority, last: Math.max(1, ...rows.map(one => placeOf(one) ?? 0)), moving }} controls={{
            picking, addCommands, coreCommands, confirm, setPicking, setConfirm, addPlan, restorePlan, cancelAdd, makeCore, cancelCore, lend, keepBackups, setArea, departments: departments.tickable, setDepartments, disconnect, refresh: load, fail: setFailure, tabs, openTab,
          }} />}
        />
      )} />
    </section>
  );
}
