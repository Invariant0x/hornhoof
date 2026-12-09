import { DISK_BUDGET_MIN_BYTES, budgetCeiling, budgetToResume, type DiskReport } from '@hornhoof/protocol';
import {
  Fragment,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
  type RefObject,
} from 'react';
import { createPortal } from 'react-dom';
import { ApiFailure, api } from '../api';
import { errorText, useLanguage, useT, type Language, type Messages } from '../i18n';
import type { MachineRow } from '../screens/machine-rows';
import type {
  CleanupFolderAgent,
  CleanupPlannedItem,
  CleanupPlanView,
  CleanupReleasedItem,
  CleanupResultView,
  CleanupSkipItem,
  DiskCompanyUsageView,
  DiskFileAreaView,
  DiskGrowthView,
  DiskMeasureView,
  DiskPermissionKey,
  DiskPermissionsView,
  DiskReasonCode,
  DiskReasonView,
  DiskResumeView,
  DiskUseView,
  MachineDiskView,
  Me,
} from '../types';
import { percent } from './Bar';
import { Block, Rows, type Row } from './CardBlocks';
import { takeEscape } from './escape';
import { diskGigabytes } from './MachineDisk';
import { clock } from './subscription';

const DISK_GB = 1_000_000_000;
/* The budgets offered at a click; any whole number of GB from the first to what the disk allows is chosen under "another size". */
const BUDGET_OPTIONS = [10 * DISK_GB, 20 * DISK_GB] as const;
const OTHER_SIZE = 'other';

/* The most a budget may be, as the machine's node judges it from its own disk: the size of the computer's disk less the
   reserve it keeps, never under the 20 GB a company has by default. */
const budgetMax = (disk: MachineDiskView): number => budgetCeiling(disk.measures.host.totalBytes, disk.hostReserveBytes);
const wholeGb = (bytes: number): number => Math.floor(bytes / DISK_GB);

/* The size typed in whole GB in bytes, or null while it is none: whole, from 10 GB to what the disk allows. */
function typedBudget(text: string, max: number): number | null {
  if (!/^\d{1,6}$/.test(text.trim())) return null;
  const bytes = Number(text.trim()) * DISK_GB;
  return bytes >= DISK_BUDGET_MIN_BYTES && bytes <= max ? bytes : null;
}

type DiskWords = Messages['machines']['diskResources'];
type DiskReportWithMachine = DiskReport & {
  machine?: Omit<MachineDiskView, 'fileAreas' | 'permissions' | 'viewOnly'> | null;
};
type DiskRights = { canBudget: boolean; canMeasure: boolean; canClean: boolean; isReader: boolean };
type MeterTone = 'normal' | 'warn' | 'stop';
type NoticeTone = 'normal' | 'warning' | 'blocked' | 'neutral';

const gbText = (language: Language, unit: string, bytes: number): string =>
  `${diskGigabytes(language, bytes)}\u00A0${unit}`;

/* As the server's own words round (#2374 admissionWords): free space, used space and a budget round down to a tenth of a
   GB, a threshold of free space and the free space work resumes at round up, so a stop never reads as room. */
const TENTH_GB = DISK_GB / 10;
const gbDown = (language: Language, unit: string, bytes: number): string => gbText(language, unit, Math.floor(bytes / TENTH_GB) * TENTH_GB);
const gbUp = (language: Language, unit: string, bytes: number): string => gbText(language, unit, Math.ceil(bytes / TENTH_GB) * TENTH_GB);

function Amount({ text }: { text: string }) {
  return <bdi className="disk-amount" dir="ltr">{text}</bdi>;
}

const METER_CLASSES: Record<MeterTone, string> = {
  normal: 'cb-bar',
  warn: 'cb-bar warn',
  stop: 'cb-bar stop',
};

function DiskMeter({ used, tone }: { used: number; tone: MeterTone }) {
  const clamped = Math.min(1, Math.max(0, used));
  return <span className={METER_CLASSES[tone]} aria-hidden="true"><i style={{ inlineSize: `${percent(clamped)}%` }} /></span>;
}

const hasNamedRight = (list: readonly string[], key: DiskPermissionKey): boolean =>
  list.includes(key) || list.includes(`machine.${key}`);

function explicitRights(perms: DiskPermissionsView): Omit<DiskRights, 'isReader'> {
  if (Array.isArray(perms)) {
    return {
      canBudget: hasNamedRight(perms, 'diskBudget'),
      canMeasure: hasNamedRight(perms, 'diskMeasure'),
      canClean: hasNamedRight(perms, 'diskClean'),
    };
  }
  const map = perms as Partial<Record<DiskPermissionKey, boolean>>;
  return {
    canBudget: Boolean(map.diskBudget),
    canMeasure: Boolean(map.diskMeasure),
    canClean: Boolean(map.diskClean),
  };
}

/* The server's own rule for a machine's disk (#2374, contract v1.3): a fresh reading and a cleanup are the machine owner's
   or the CEO's; someone else who sees the whole company, or decides for it, gets none. */
function defaultActRight(row: MachineRow, me: Me): boolean {
  return joinedBy(row, me) || me.person.isOwner;
}

const joinedBy = (row: MachineRow, me: Me): boolean => Boolean(row.owner && row.owner.id === me.person.id);

/* The budget and the reserve are kept once for the whole computer, for every company on it: only the one who joined it sets
   them, and no one on the server's own computer, whose built-in node runs every company of the server (#2374). A cleanup
   reaches every installation on the computer, so it follows the same rule. */
const defaultBudgetRight = (row: MachineRow, me: Me): boolean => joinedBy(row, me) && !row.server;

const hasAnyRight = (r: Omit<DiskRights, 'isReader'>): boolean =>
  r.canBudget || r.canMeasure || r.canClean;

function isReaderAccess(disk: MachineDiskView, act: boolean, anyRight: boolean, diskUse: DiskUseView | null | undefined): boolean {
  if (disk.viewOnly) return true;
  return !anyRight && !act && !diskUse;
}

function resolveRights(disk: MachineDiskView, row: MachineRow, me: Me): DiskRights {
  const act = defaultActRight(row, me);
  /* Actions follow the rights the server names; without them, the server's rule for the machine, so nothing is offered
     that it refuses. */
  const named = disk.permissions ? explicitRights(disk.permissions) : { canBudget: defaultBudgetRight(row, me), canMeasure: act, canClean: defaultBudgetRight(row, me) };
  /* No word of one company sets the budget of, or cleans, the server's own computer, whatever the flags say. */
  const base = row.server ? { ...named, canBudget: false, canClean: false } : named;
  if (isReaderAccess(disk, act, hasAnyRight(base), row.diskUse)) {
    return { canBudget: false, canMeasure: false, canClean: false, isReader: true };
  }
  return { ...base, isReader: false };
}

function firstDefined<T>(a: T | undefined, b: T | undefined, c?: T | undefined): T | undefined {
  if (a !== undefined) return a;
  return b !== undefined ? b : c;
}

function mergeBudgetUsage(base: MachineDiskView['budget'], use: DiskUseView | null, physical: MachineDiskView['physical']): MachineDiskView['budget'] {
  const u = use ?? ({} as Partial<DiskUseView>);
  const p = physical ?? ({} as NonNullable<MachineDiskView['physical']>);
  return {
    ...base,
    sharedBytes: firstDefined(base.sharedBytes, u.sharedBytes, p.sharedBytes),
    unattributedBytes: firstDefined(base.unattributedBytes, u.unattributedBytes, p.unattributedBytes),
    byCompany: firstDefined(base.byCompany, u.byCompany, p.byCompany),
    installations: firstDefined(base.installations, u.installations),
    growth: firstDefined(base.growth, u.growth),
    partial: firstDefined(base.partial, u.partial),
  };
}

function fallbackAreas(disk: MachineDiskView, row: MachineRow, me: Me): DiskFileAreaView[] {
  if (disk.fileAreas) return disk.fileAreas;
  const store = row.fileStore;
  if (!store || store.areaBytes <= 0) return [];
  return [{ id: store.id, name: me.company.name, usedBytes: store.usedBytes, limitBytes: store.areaBytes }];
}

function rawMachineDisk(row: MachineRow): MachineDiskView | null {
  if (row.disk) return row.disk;
  const report = row.load?.disk as DiskReportWithMachine | undefined;
  return report?.machine ? { ...report.machine } : null;
}

function resolveMachineDisk(row: MachineRow, me: Me): MachineDiskView | null {
  const raw = rawMachineDisk(row);
  if (!raw) return null;
  const budget = mergeBudgetUsage(raw.budget, row.diskUse ?? null, raw.physical);
  return { ...raw, budget, fileAreas: fallbackAreas(raw, row, me) };
}

export function diskAdmissionTrouble(row: MachineRow): boolean {
  const raw = rawMachineDisk(row);
  if (!row.online || !raw) return false;
  const { turn, light, heavy } = raw.admission;
  return [turn, light, heavy].some(a => a.status !== 'allowed') || budgetReason(raw.budget) !== null;
}

/* The old disk-by-part block stands only for a node that sends no machine-wide report: one figure, from one source. */
export const hasMachineDiskReport = (row: MachineRow): boolean => rawMachineDisk(row) !== null;

function shouldReplaceReason(prev: DiskReasonView | undefined, next: DiskReasonView): boolean {
  if (!prev) return true;
  return prev.effect !== 'stop' && next.effect === 'stop';
}

function collectReasons(admission: MachineDiskView['admission']): DiskReasonView[] {
  const map = new Map<string, DiskReasonView>();
  for (const group of [admission.heavy, admission.light, admission.turn]) {
    for (const r of group.reasons) {
      const key = `${r.code}:${r.scope}`;
      if (shouldReplaceReason(map.get(key), r)) map.set(key, r);
    }
  }
  return [...map.values()];
}

/* The budget holds heavy work while what is used and let in is past it, as the server's admission does (#2374), even where
   the admission read last does not say so yet: a fresh host reading lifts no pause of the budget. */
function budgetReason(budget: MachineDiskView['budget']): DiskReasonView | null {
  const actual = budget.usedBytes + budget.reservedBytes;
  if (budget.limitBytes <= 0 || actual <= budget.limitBytes) return null;
  return { code: 'budget_exhausted', scope: 'budget', effect: 'stop', actualBytes: actual, thresholdBytes: budget.limitBytes, resume: { measured: true } };
}

/* The reasons the status stands on: the worst of the host reserve, the Docker VM threshold and the budget. */
function diskReasons(disk: MachineDiskView): DiskReasonView[] {
  const reasons = collectReasons(disk.admission);
  const own = budgetReason(disk.budget);
  return own && !reasons.some(r => r.code === 'budget_exhausted') ? [...reasons, own] : reasons;
}

function resumeAmount(language: Language, unit: string, resume: DiskResumeView): string | null {
  if ('freeAtLeastBytes' in resume) return gbUp(language, unit, resume.freeAtLeastBytes);
  if ('usedAtMostBytes' in resume) return gbDown(language, unit, resume.usedAtMostBytes);
  return null;
}

function actualOrNoReading(w: DiskWords, language: Language, bytes: number | null): string {
  return bytes === null ? w.noReading : gbDown(language, w.unit, bytes);
}

const REASON_FORMATTERS: Record<DiskReasonCode, (w: DiskWords, language: Language, r: DiskReasonView) => string> = {
  host_reserve: (w, lang, r) => {
    const fn = r.effect === 'stop' ? w.stopHost : w.warnHost;
    return fn(actualOrNoReading(w, lang, r.actualBytes), gbUp(lang, w.unit, r.thresholdBytes), resumeAmount(lang, w.unit, r.resume));
  },
  vm_threshold: (w, lang, r) => {
    const fn = r.effect === 'stop' ? w.stopVm : w.warnVm;
    return fn(actualOrNoReading(w, lang, r.actualBytes), gbUp(lang, w.unit, r.thresholdBytes), resumeAmount(lang, w.unit, r.resume));
  },
  budget_exhausted: (w, lang, r) => {
    const fn = r.effect === 'stop' ? w.stopQuota : w.warnQuota;
    return fn(actualOrNoReading(w, lang, r.actualBytes), gbDown(lang, w.unit, r.thresholdBytes), resumeAmount(lang, w.unit, r.resume));
  },
  measure_unavailable: (w, _lang, r) => (r.scope === 'dockerVm' ? w.vmUnknownHint : w.hostUnknownHint),
  measure_expired: (w, lang, r) => {
    const fn = r.scope === 'dockerVm' ? w.expiredVmHint : w.expiredHostHint;
    return fn(actualOrNoReading(w, lang, r.actualBytes), clock(lang, r.measuredAt ?? null));
  },
};

/* A reason in words; one of a newer server that this screen does not know yet stays visible by its code. */
function reasonLine(w: DiskWords, language: Language, r: DiskReasonView): string {
  const format = Object.hasOwn(REASON_FORMATTERS, r.code) ? REASON_FORMATTERS[r.code] : null;
  return format ? format(w, language, r) : w.otherReason(String(r.code));
}

function singleRemedy(w: DiskWords, code: DiskReasonCode, canRaiseBudget: boolean): string {
  if (code === 'measure_unavailable') return w.hostUnknownNext;
  if (code === 'host_reserve' || code === 'measure_expired') return w.hostRemedy;
  return canRaiseBudget ? w.quotaRemedy : w.cleanupRemedy;
}

function remedyLines(w: DiskWords, reasons: DiskReasonView[], canRaiseBudget: boolean, isReader: boolean): string[] {
  if (!reasons.length) return [];
  if (isReader) return [w.contact];
  return [...new Set(reasons.map(r => singleRemedy(w, r.code, canRaiseBudget)))];
}

const isHostUnavailableReason = (r: DiskReasonView): boolean =>
  r.code === 'measure_unavailable' && r.scope === 'host';

/* The worst of what the server's admission says and its reasons: work it holds is never shown as normal, even where it gives
   no reason, and an effect this screen does not know counts as a stop. */
function noticeTone(reasons: DiskReasonView[], admission: MachineDiskView['admission']): NoticeTone {
  const statuses = [admission.turn.status, admission.light.status, admission.heavy.status];
  if (statuses.includes('stopped') || reasons.some(r => r.effect !== 'warn')) return 'blocked';
  if (reasons.length && reasons.every(isHostUnavailableReason)) return 'neutral';
  return reasons.length || statuses.some(status => status !== 'allowed') ? 'warning' : 'normal';
}

/* A pause names the work it holds: everything where turns wait, checks and builds where short checks wait, else only builds,
   full checks and new working copies (the budget holds only those). */
function stoppedHeading(w: DiskWords, admission: MachineDiskView['admission']): string {
  if (admission.turn.status === 'stopped') return w.stopped;
  return admission.light.status === 'stopped' ? w.stoppedChecks : w.stoppedHeavy;
}

function noticeHeading(w: DiskWords, tone: NoticeTone, admission: MachineDiskView['admission']): string {
  const headings: Record<Exclude<NoticeTone, 'blocked'>, string> = {
    normal: w.normal,
    warning: w.warning,
    neutral: w.hostUnavailableTitle,
  };
  return tone === 'blocked' ? stoppedHeading(w, admission) : headings[tone];
}

function DiskStatusNotice({
  w,
  language,
  disk,
  reasons,
  canBudget,
  isReader,
  inReport = false,
}: {
  w: DiskWords;
  language: Language;
  disk: MachineDiskView;
  reasons: DiskReasonView[];
  canBudget: boolean;
  isReader: boolean;
  inReport?: boolean;
}) {
  const tone = noticeTone(reasons, disk.admission);
  const canRaise = canBudget && disk.budget.limitBytes < budgetMax(disk);
  const lines = reasons.length ? reasons.map(r => reasonLine(w, language, r)) : tone === 'normal' ? [w.normalHint] : [];
  const remedies = remedyLines(w, reasons, canRaise, isReader);
  const cls = inReport ? `cb-disk-notice ${tone}` : `cb-disk-notice ${tone} wide`;
  return (
    <div className={cls} role={inReport ? undefined : 'status'}>
      <p><strong>{noticeHeading(w, tone, disk.admission)}</strong></p>
      {lines.map((line, i) => <p key={`r-${i}`}>{line}</p>)}
      {remedies.map((line, i) => <p key={`m-${i}`}>{line}</p>)}
    </div>
  );
}

/* A reading is expired where it says so or where the server's admission found it too old to count (only admission marks it,
   #2374), so the block never shows as fresh what the status calls expired. */
const isExpired = (m: DiskMeasureView, reasons: DiskReasonView[]): boolean =>
  m.state === 'expired' || reasons.some(r => r.code === 'measure_expired' && r.scope === m.scope);

function measureUsedNode(w: DiskWords, language: Language, m: DiskMeasureView): ReactNode {
  if (m.state === 'unavailable' || m.totalBytes === null || m.freeBytes === null) return w.noReading;
  return <Amount text={gbDown(language, w.unit, Math.max(0, m.totalBytes - m.freeBytes))} />;
}

function measureFreeNode(w: DiskWords, language: Language, m: DiskMeasureView, expired: boolean): ReactNode {
  if (m.state === 'unavailable' || m.freeBytes === null) return w.noReading;
  const value = <Amount text={gbDown(language, w.unit, m.freeBytes)} />;
  if (!expired) return value;
  return <>{value} <span className="muted">{w.outdatedMark(clock(language, m.measuredAt))}</span></>;
}

function useFocusAfterBusy(busy: boolean, targetRef: RefObject<HTMLButtonElement | null>): () => void {
  const restore = useRef(false);
  useLayoutEffect(() => {
    if (busy || !restore.current) return;
    restore.current = false;
    targetRef.current?.focus();
  }, [busy, targetRef]);
  return () => {
    restore.current = true;
  };
}

function UnavailableWhyNote({ measure }: { measure: DiskMeasureView }) {
  if (measure.state !== 'unavailable' || !measure.why) return null;
  return <p className="cb-note">{measure.why}</p>;
}

function HostRefreshedNote({ w, language, measure, confirmed, expired }: { w: DiskWords; language: Language; measure: DiskMeasureView; confirmed: boolean; expired: boolean }) {
  if (!confirmed || expired || measure.state === 'unavailable' || measure.freeBytes === null) return null;
  return <p className="cb-note" role="status">{w.hostRefreshed(gbDown(language, w.unit, measure.freeBytes))}</p>;
}

/* The server answers a request for a reading or a budget as soon as it told the machine (202); what changed shows only once
   the machine's next report carries it. requested: the value the request was made against, until the report differs. */
function useConfirmedChange<T>(current: T, onConfirmed: (value: T) => void) {
  const [requested, setRequested] = useState<{ from: T } | null>(null);
  useEffect(() => {
    if (!requested || Object.is(current, requested.from)) return;
    setRequested(null);
    onConfirmed(current);
  }, [current, requested, onConfirmed]);
  return { pending: requested !== null, request: (from: T) => setRequested({ from }) };
}

function FailureAlert({ t, failure }: { t: Messages; failure: unknown }) {
  if (failure === null) return null;
  return <p className="alert" role="alert">{errorText(t, failure)}</p>;
}

function HostRefreshButton({
  w,
  canMeasure,
  busy,
  btnRef,
  onClick,
}: {
  w: DiskWords;
  canMeasure: boolean;
  busy: boolean;
  btnRef: RefObject<HTMLButtonElement | null>;
  onClick: () => void;
}) {
  if (!canMeasure) return null;
  return (
    <button ref={btnRef} className="act" type="button" disabled={busy} onClick={onClick}>
      {busy ? w.refreshingHost : w.refreshHost}
    </button>
  );
}

function HostDiskBlock({
  w,
  t,
  language,
  machineId,
  measure,
  reasons,
  reserveBytes,
  canMeasure,
  refresh,
  onAnnounce,
}: {
  w: DiskWords;
  t: Messages;
  language: Language;
  machineId: string;
  measure: DiskMeasureView;
  reasons: DiskReasonView[];
  reserveBytes: number;
  canMeasure: boolean;
  refresh: () => Promise<void>;
  onAnnounce: (msg: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [confirmedAt, setConfirmedAt] = useState<string | null | undefined>(undefined);
  const [failure, setFailure] = useState<unknown>(null);
  const btnRef = useRef<HTMLButtonElement>(null);
  const markFocus = useFocusAfterBusy(busy, btnRef);
  const expired = isExpired(measure, reasons);
  const onConfirmed = useCallback((at: string | null) => {
    setConfirmedAt(at);
    onAnnounce(measure.freeBytes === null ? w.noReading : w.hostRefreshed(gbDown(language, w.unit, measure.freeBytes)));
  }, [measure.freeBytes, onAnnounce, w, language]);
  const reading = useConfirmedChange(measure.measuredAt, onConfirmed);

  const onRefresh = async () => {
    if (busy) return;
    setBusy(true);
    setFailure(null);
    markFocus();
    const from = measure.measuredAt;
    try {
      await api.post(`/api/machines/${machineId}/disk-measure`);
      reading.request(from);
      await refresh();
    } catch (err) {
      setFailure(err);
    } finally {
      setBusy(false);
    }
  };

  const action = canMeasure ? <HostRefreshButton w={w} canMeasure={canMeasure} busy={busy} btnRef={btnRef} onClick={() => void onRefresh()} /> : undefined;
  const rows: Row[] = [
    ['used', w.used, measureUsedNode(w, language, measure)],
    ['available', w.available, measureFreeNode(w, language, measure, expired)],
    ['reserve', w.reserve, <><Amount text={gbUp(language, w.unit, reserveBytes)} /> <span className="muted">{w.reserveHint}</span></>],
  ];

  return (
    <Block title={w.host} actions={action}>
      <Rows rows={rows} />
      <p className="cb-note">{w.hostHint}</p>
      <UnavailableWhyNote measure={measure} />
      {reading.pending && <p className="cb-note" role="status">{w.hostRequested}</p>}
      <HostRefreshedNote w={w} language={language} measure={measure} confirmed={confirmedAt !== undefined && confirmedAt === measure.measuredAt} expired={expired} />
      <FailureAlert t={t} failure={failure} />
    </Block>
  );
}

function VmDiskBlock({ w, language, measure, reasons }: { w: DiskWords; language: Language; measure: DiskMeasureView; reasons: DiskReasonView[] }) {
  const rows: Row[] = [
    ['used', w.used, measureUsedNode(w, language, measure)],
    ['available', w.available, measureFreeNode(w, language, measure, isExpired(measure, reasons))],
  ];
  return (
    <Block title={w.vm}>
      <Rows rows={rows} />
      <p className="cb-note">{w.vmHint}</p>
      <UnavailableWhyNote measure={measure} />
    </Block>
  );
}

function ratioMeterTone(total: number, limitBytes: number): MeterTone {
  if (limitBytes <= 0) return 'normal';
  if (total >= limitBytes) return 'stop';
  return total / limitBytes >= 0.9 ? 'warn' : 'normal';
}

function budgetMeterTone(budget: MachineDiskView['budget'], reasons: DiskReasonView[]): MeterTone {
  const reason = reasons.find(r => r.code === 'budget_exhausted');
  if (reason) return reason.effect === 'stop' ? 'stop' : 'warn';
  return ratioMeterTone(budget.usedBytes + budget.reservedBytes, budget.limitBytes);
}

function budgetUsedLine(w: DiskWords, language: Language, budget: MachineDiskView['budget']): string {
  const used = gbDown(language, w.unit, budget.usedBytes);
  const limit = gbDown(language, w.unit, budget.limitBytes);
  if (budget.reservedBytes > 0) return w.ofWithReserved(used, gbDown(language, w.unit, budget.reservedBytes), limit);
  return w.of(used, limit);
}

function QuotaSelectField({
  w,
  t,
  language,
  selectId,
  choice,
  current,
  typed,
  maxBytes,
  busy,
  failure,
  invalid,
  saveRef,
  onChoose,
  onType,
  onSave,
}: {
  w: DiskWords;
  t: Messages;
  language: Language;
  selectId: string;
  choice: string;
  current: number;
  typed: string;
  maxBytes: number;
  busy: boolean;
  failure: unknown;
  invalid: boolean;
  saveRef: RefObject<HTMLButtonElement | null>;
  onChoose: (next: string) => void;
  onType: (next: string) => void;
  onSave: () => void;
}) {
  const errorId = useId();
  const rangeId = useId();
  const typedId = useId();
  const hasError = failure !== null;
  const sizes = [...new Set<number>([...BUDGET_OPTIONS, current])].toSorted((a, b) => a - b);
  const other = choice === OTHER_SIZE;
  return (
    <div className="field disk-budget-field">
      <div className="disk-budget-form">
        <span className="cb-select">
          <select
            id={selectId}
            value={choice}
            disabled={busy}
            aria-invalid={hasError && !other ? 'true' : undefined}
            aria-describedby={hasError ? errorId : undefined}
            onChange={e => onChoose(e.target.value)}
          >
            {sizes.map(opt => (
              <option key={opt} value={String(opt)}>{gbText(language, w.unit, opt)}</option>
            ))}
            <option value={OTHER_SIZE}>{w.otherSize}</option>
          </select>
        </span>
        {other && (
          <span className="disk-budget-size">
            <label className="sr" htmlFor={typedId}>{w.sizeLabel(w.unit)}</label>
            <input
              id={typedId}
              type="text"
              inputMode="numeric"
              autoComplete="off"
              value={typed}
              disabled={busy}
              aria-invalid={invalid || (hasError && other) ? 'true' : undefined}
              aria-describedby={`${rangeId}${hasError ? ` ${errorId}` : ''}`}
              onChange={e => onType(e.target.value)}
            />
            <span aria-hidden="true">{w.unit}</span>
          </span>
        )}
        <button ref={saveRef} className="btn" type="button" disabled={busy || invalid} onClick={onSave}>
          {busy ? w.saving : w.save}
        </button>
      </div>
      {other && <p id={rangeId} className={invalid ? 'bad' : 'cb-note'}>{w.sizeRange(gbText(language, w.unit, DISK_BUDGET_MIN_BYTES), gbText(language, w.unit, wholeGb(maxBytes) * DISK_GB))}</p>}
      {hasError && <p id={errorId} className="bad" role="alert">{errorText(t, failure)}</p>}
    </div>
  );
}

function QuotaFootnotes({
  w,
  language,
  usedBytes,
  cleanupDone,
  saved,
  pending,
}: {
  w: DiskWords;
  language: Language;
  usedBytes: number;
  cleanupDone: boolean;
  saved: boolean;
  pending: boolean;
}) {
  return (
    <>
      {cleanupDone && <p className="cb-note">{w.physicalAfter(gbDown(language, w.unit, usedBytes))}</p>}
      {pending && <p className="cb-note" role="status">{w.budgetRequested}</p>}
      {saved && <p className="cb-note" role="status">{w.saved}</p>}
    </>
  );
}

/* What a company that takes more than its budget reads: how much it takes and of how much, and the size at which work starts
   again at once, or that the disk cannot hold one. */
function overBudgetNote(w: DiskWords, language: Language, budget: MachineDiskView['budget'], maxBytes: number): string | null {
  const total = budget.usedBytes + budget.reservedBytes;
  if (budget.limitBytes <= 0 || total <= budget.limitBytes) return null;
  const used = gbDown(language, w.unit, total);
  const limit = gbDown(language, w.unit, budget.limitBytes);
  const start = budgetToResume(budget.usedBytes, budget.reservedBytes);
  return start <= maxBytes ? w.overBudget(used, limit, gbText(language, w.unit, start)) : w.overDisk(used, limit, gbText(language, w.unit, wholeGb(maxBytes) * DISK_GB));
}

/* The size the field starts at where it is typed: for a company over its budget what lets work in again, never above what the
   disk allows; else the budget it has. */
function startSize(budget: MachineDiskView['budget'], maxBytes: number): string {
  const over = budget.limitBytes > 0 && budget.usedBytes + budget.reservedBytes > budget.limitBytes;
  if (!over) return String(Math.ceil(budget.limitBytes / DISK_GB));
  return String(Math.min(Math.ceil(budgetToResume(budget.usedBytes, budget.reservedBytes) / DISK_GB), wholeGb(maxBytes)));
}

/* What the field shows and would send: the size chosen in the list or "another size" with what is typed of it, and the
   bytes of it, none while what is typed is no budget. */
function budgetChoice(draft: string | null, typedText: string | null, budget: MachineDiskView['budget'], maxBytes: number): { choice: string; typed: string; chosen: number | null } {
  const choice = draft ?? String(budget.limitBytes);
  const typed = typedText ?? startSize(budget, maxBytes);
  return { choice, typed, chosen: choice === OTHER_SIZE ? typedBudget(typed, maxBytes) : Number(choice) };
}

function QuotaBlock({
  w,
  t,
  language,
  machineId,
  budget,
  maxBytes,
  reasons,
  canBudget,
  cleanupDone,
  refresh,
  onAnnounce,
}: {
  w: DiskWords;
  t: Messages;
  language: Language;
  machineId: string;
  budget: MachineDiskView['budget'];
  maxBytes: number;
  reasons: DiskReasonView[];
  canBudget: boolean;
  cleanupDone: boolean;
  refresh: () => Promise<void>;
  onAnnounce: (msg: string) => void;
}) {
  const selectId = useId();
  /* The size chosen in the list, or "another size" with what is typed; none while the card shows the budget it has. */
  const [draft, setDraft] = useState<string | null>(null);
  const [typedText, setTypedText] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const saveRef = useRef<HTMLButtonElement>(null);
  const markFocus = useFocusAfterBusy(busy, saveRef);
  const [sent, setSent] = useState<number | null>(null);
  const onConfirmed = useCallback(() => {
    setDraft(null);
    setTypedText(null);
    setSaved(true);
    onAnnounce(w.saved);
  }, [onAnnounce, w]);

  /* Saved only once the machine's report carries the budget asked for; until then the choice stays as made. */
  useEffect(() => {
    if (sent === null || budget.limitBytes !== sent) return;
    setSent(null);
    onConfirmed();
  }, [sent, budget.limitBytes, onConfirmed]);

  const { choice, typed, chosen } = budgetChoice(draft, typedText, budget, maxBytes);
  const total = budget.usedBytes + budget.reservedBytes;
  const ratio = budget.limitBytes > 0 ? total / budget.limitBytes : 0;

  const onChoose = (next: string) => {
    setDraft(next);
    setFailure(null);
    setSaved(false);
    setSent(null);
  };

  const onType = (next: string) => {
    setTypedText(next);
    setFailure(null);
    setSaved(false);
    setSent(null);
  };

  const onSave = async () => {
    if (busy || chosen === null) return;
    setBusy(true);
    setFailure(null);
    setSaved(false);
    markFocus();
    try {
      await api.patch(`/api/machines/${machineId}/disk-budget`, { limitBytes: chosen });
      setDraft(choice === OTHER_SIZE ? choice : String(chosen));
      setSent(chosen);
      await refresh();
    } catch (err) {
      setFailure(err);
    } finally {
      setBusy(false);
    }
  };

  const rows: (Row | false)[] = [
    [
      'used',
      w.usedQuota,
      <span className="cb-meter">
        <span className="disk-reading-line"><bdi>{budgetUsedLine(w, language, budget)}</bdi></span>
        <DiskMeter used={ratio} tone={budgetMeterTone(budget, reasons)} />
      </span>,
    ],
    canBudget && [
      'new-budget',
      <label htmlFor={selectId}>{w.newQuota}</label>,
      <QuotaSelectField
        w={w}
        t={t}
        language={language}
        selectId={selectId}
        choice={choice}
        current={budget.limitBytes}
        typed={typed}
        maxBytes={maxBytes}
        busy={busy}
        failure={failure}
        invalid={chosen === null}
        saveRef={saveRef}
        onChoose={onChoose}
        onType={onType}
        onSave={() => void onSave()}
      />,
    ],
  ];
  const overNote = overBudgetNote(w, language, budget, maxBytes);

  return (
    <Block wide title={w.quota}>
      <p className="cb-note">{w.quotaHint}</p>
      {overNote && <p className="cb-note" role="status">{overNote}</p>}
      <Rows rows={rows} />
      <p className="cb-note">{w.physical}</p>
      <QuotaFootnotes w={w} language={language} usedBytes={budget.usedBytes} cleanupDone={cleanupDone} saved={saved} pending={sent !== null} />
    </Block>
  );
}

/* Bytes of no company (companyId null) belong to none, and a company of another name is another company, never this one. */
function companyLabel(companyId: string | null | undefined, companyName: string | null | undefined, me: Me, w: DiskWords): string {
  if (companyName) return companyName;
  if (companyId === me.company.id) return me.company.name;
  return companyId ? w.otherCompany : w.noCompany;
}

const companyRowName = (entry: DiskCompanyUsageView, me: Me, w: DiskWords): string => companyLabel(entry.companyId, entry.companyName, me, w);

function companyEntryKey(item: DiskCompanyUsageView): string {
  if (item.companyId) return item.companyId;
  return item.companyName ?? 'no-company';
}

function sumCompanyRows(entries: DiskCompanyUsageView[], me: Me, w: DiskWords): [string, ReactNode, number][] {
  const sums = new Map<string, { label: string; bytes: number }>();
  for (const item of entries) {
    const key = companyEntryKey(item);
    const prev = sums.get(key);
    const label = prev ? prev.label : companyRowName(item, me, w);
    sums.set(key, { label, bytes: (prev ? prev.bytes : 0) + item.bytes });
  }
  return [...sums.entries()].map(([key, v]) => [key, <bdi>{v.label}</bdi>, v.bytes]);
}

function sumKindRows(entries: DiskCompanyUsageView[], w: DiskWords): [string, ReactNode, number][] {
  const sums = new Map<string, number>();
  for (const item of entries) sums.set(item.kind, (sums.get(item.kind) ?? 0) + item.bytes);
  return [...sums.entries()].map(([kind, bytes]) => [kind, w.kinds[kind] ?? kind, bytes]);
}

function sharedTailRows(w: DiskWords, budget: MachineDiskView['budget']): [string, ReactNode, number][] {
  const tail: [string, ReactNode, number][] = [];
  if (budget.sharedBytes !== undefined) tail.push(['shared', w.shared, budget.sharedBytes]);
  if (budget.unattributedBytes !== undefined) tail.push(['unattributed', w.unattributed, budget.unattributedBytes]);
  return tail;
}

function BreakdownSection({ title, language, unit, rows }: { title: string; language: Language; unit: string; rows: [string, ReactNode, number][] }) {
  return (
    <section className="disk-breakdown">
      <h5>{title}</h5>
      <dl className="disk-breakdown-rows">
        {rows.map(([key, label, bytes]) => (
          <Fragment key={key}>
            <dt>{label}</dt>
            <dd><Amount text={gbText(language, unit, bytes)} /></dd>
          </Fragment>
        ))}
      </dl>
    </section>
  );
}

const growthCompanyName = (growth: DiskGrowthView, me: Me, w: DiskWords): string => companyLabel(growth.companyId, growth.companyName, me, w);

function GrowthNote({ w, language, me, growth }: { w: DiskWords; language: Language; me: Me; growth: DiskGrowthView }) {
  const company = growthCompanyName(growth, me, w);
  const kind = w.kinds[growth.kind] ?? growth.kind;
  const sign = growth.deltaBytes >= 0 ? '+' : '-';
  const delta = `${sign}${gbText(language, w.unit, Math.abs(growth.deltaBytes))}`;
  return <p className="cb-note">{w.growth(company, kind, delta)}</p>;
}

function installationRows(language: Language, unit: string, budget: MachineDiskView['budget'], isReader: boolean): Row[] {
  if (isReader || !budget.installations) return [];
  return budget.installations.map(i => [`inst-${i.id}`, <bdi>{i.name}</bdi>, <Amount text={gbText(language, unit, i.bytes)} />]);
}

function UsageNotes({ w, budget, isReader }: { w: DiskWords; budget: MachineDiskView['budget']; isReader: boolean }) {
  return (
    <>
      <p className="cb-note">{w.physical}</p>
      {!isReader && budget.sharedBytes !== undefined && <p className="cb-note">{w.sharedHint}</p>}
      {!isReader && budget.unattributedBytes !== undefined && <p className="cb-note">{w.unattributedHint}</p>}
      {Boolean(budget.partial) && <p className="cb-note">{w.partialHint}</p>}
    </>
  );
}

function UsageBreakdowns({
  w,
  language,
  me,
  entries,
  tail,
  isReader,
}: {
  w: DiskWords;
  language: Language;
  me: Me;
  entries: DiskCompanyUsageView[] | undefined;
  tail: [string, ReactNode, number][];
  isReader: boolean;
}) {
  if (isReader || !entries?.length) return null;
  return (
    <div className="disk-breakdowns">
      <BreakdownSection title={w.byCompany} language={language} unit={w.unit} rows={[...sumCompanyRows(entries, me, w), ...tail]} />
      <BreakdownSection title={w.byType} language={language} unit={w.unit} rows={[...sumKindRows(entries, w), ...tail]} />
    </div>
  );
}

function UsageBlock({ w, language, me, budget, isReader }: { w: DiskWords; language: Language; me: Me; budget: MachineDiskView['budget']; isReader: boolean }) {
  const tail = isReader ? [] : sharedTailRows(w, budget);
  const mainRows: Row[] = [
    ['all', w.all, <strong className="disk-metric"><Amount text={gbText(language, w.unit, budget.usedBytes)} /></strong>],
    ...installationRows(language, w.unit, budget, isReader),
    ...tail.map(([k, label, bytes]): Row => [k, label, <Amount text={gbText(language, w.unit, bytes)} />]),
  ];

  return (
    <Block wide title={w.total}>
      <Rows rows={mainRows} />
      <UsageNotes w={w} budget={budget} isReader={isReader} />
      <UsageBreakdowns w={w} language={language} me={me} entries={budget.byCompany} tail={tail} isReader={isReader} />
      {!isReader && budget.growth && <GrowthNote w={w} language={language} me={me} growth={budget.growth} />}
    </Block>
  );
}

function FileAreasBlock({ w, language, areas }: { w: DiskWords; language: Language; areas: DiskFileAreaView[] }) {
  const rows: Row[] = areas.map(area => [
    area.id,
    <bdi>{area.name}</bdi>,
    <span className="disk-reading-line">
      <Amount text={gbText(language, w.unit, area.usedBytes)} /> {w.ofWord} <Amount text={gbText(language, w.unit, area.limitBytes)} />
    </span>,
  ]);
  return (
    <Block wide title={w.filesTitle}>
      <p className="cb-note">{w.filesHint}</p>
      <Rows rows={rows} />
    </Block>
  );
}

/* An employee's folder by the employee's name, or by the start of its id where no employee of the company has it. */
function agentFolderLabel(w: DiskWords, id: string, agent: CleanupFolderAgent): string {
  return w.cleanup.agentFolder(agent.name ?? id.split('/').pop()!.slice(0, 8), agent.state);
}

/* A folder of an employee no longer here that holds unsaved work, which the owner may choose to remove anyway. */
const isChoosable = (item: CleanupSkipItem): item is CleanupSkipItem & { id: string } =>
  Boolean(item.agent && item.id && (item.reason === 'uncommitted' || item.reason === 'unpushed'));

/* What the owner chose of the folders with unsaved work, and how a choice changes. */
type UnsavedChoice = { chosen: readonly string[]; toggle(id: string): void };

function cleanupEntryLabel(entry: CleanupPlannedItem | CleanupReleasedItem, kinds: Record<string, string>, w?: DiskWords): string {
  if (entry.label) return entry.label;
  if (w && 'agent' in entry && entry.agent) return agentFolderLabel(w, entry.id, entry.agent);
  const mapped = entry.kind ? kinds[entry.kind] : undefined;
  return mapped ?? entry.id;
}

function candidateRows(w: DiskWords, language: Language, plan: CleanupPlanView): [string, ReactNode, ReactNode][] {
  if (plan.take?.length) {
    return plan.take.map((item, i) => [
      `${item.id}-${i}`,
      cleanupEntryLabel(item, w.cleanup.candidateKinds, w),
      <Amount text={gbText(language, w.unit, item.bytes)} />,
    ]);
  }
  return (plan.eligible ?? []).map((item, i) => [
    `${item.object}-${i}`,
    w.cleanup.candidateKinds[item.object] ?? item.object,
    <Amount text={gbText(language, w.unit, item.expectedBytes)} />,
  ]);
}

function releasedRows(w: DiskWords, language: Language, items: (CleanupReleasedItem | string)[] | undefined): [string, ReactNode, ReactNode][] {
  return (items ?? []).map((entry, i) => {
    if (typeof entry === 'string') return [`rel-${i}`, <bdi>{entry}</bdi>, ''];
    return [`${entry.id}-${i}`, cleanupEntryLabel(entry, w.cleanup.doneKinds), <Amount text={gbText(language, w.unit, entry.bytes)} />];
  });
}

function skipKeyId(item: CleanupSkipItem): string {
  if (item.id) return item.id;
  return item.object ?? item.reason;
}

function skipItemLabel(w: DiskWords, item: CleanupSkipItem): ReactNode {
  if (item.agent && item.id) return <bdi>{agentFolderLabel(w, item.id, item.agent)}</bdi>;
  const mapped = w.cleanup.skipItems[item.reason];
  if (mapped) return mapped;
  return <bdi>{skipKeyId(item)}</bdi>;
}

/* The owner's choice to remove a folder with unsaved work anyway, on its row: off until the owner turns it on. */
function UnsavedToggle({ w, item, choice, busy, folderId }: { w: DiskWords; item: CleanupSkipItem & { id: string }; choice: UnsavedChoice; busy: boolean; folderId: string }) {
  return (
    <label className="disk-unsaved-choice">
      <input type="checkbox" aria-describedby={folderId} checked={choice.chosen.includes(item.id)} disabled={busy} onChange={() => choice.toggle(item.id)} />
      <span>{w.cleanup.removeUnsaved}</span>
    </label>
  );
}

function SkipSection({ heading, w, language, skips, choice, busy = false }: { heading: string; w: DiskWords; language: Language; skips: CleanupSkipItem[]; choice?: UnsavedChoice; busy?: boolean }) {
  const rowId = useId();
  if (!skips.length) return null;
  return (
    <>
      <h3>{heading}</h3>
      <dl className="disk-skip-facts">
        {skips.map((s, i) => (
          <Fragment key={`${skipKeyId(s)}-${s.reason}-${i}`}>
            <dt id={`${rowId}-${i}`}>{skipItemLabel(w, s)}</dt>
            <dd>
              {s.bytes !== undefined && <Amount text={gbText(language, w.unit, s.bytes)} />}
              <span className="muted">{w.cleanup.skipReasons[s.reason] ?? s.reason}</span>
              {s.agent && s.path && <span className="muted">{w.cleanup.unsavedAt(s.path)}</span>}
              {choice && isChoosable(s) && <UnsavedToggle w={w} item={s} choice={choice} busy={busy} folderId={`${rowId}-${i}`} />}
            </dd>
          </Fragment>
        ))}
      </dl>
    </>
  );
}

function wrappedFocusTarget(shiftKey: boolean, first: HTMLElement, last: HTMLElement): HTMLElement | null {
  if (shiftKey) return document.activeElement === first ? last : null;
  return document.activeElement === last ? first : null;
}

const TABBABLE = 'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

/* Where focus is on nothing the order holds (the report's title, or the dialog itself while its buttons wait), Tab goes to
   the first and Shift+Tab to the last; with nothing to go to, focus stays inside. */
function trapTarget(shiftKey: boolean, items: HTMLElement[]): HTMLElement | null {
  const first = items[0]!;
  const last = items[items.length - 1]!;
  if (!items.includes(document.activeElement as HTMLElement)) return shiftKey ? last : first;
  return wrappedFocusTarget(shiftKey, first, last);
}

function trapDialogTab(e: ReactKeyboardEvent<HTMLDivElement>, box: HTMLDivElement | null) {
  if (e.key !== 'Tab' || !box) return;
  const items = [...box.querySelectorAll<HTMLElement>(TABBABLE)];
  const target = items.length ? trapTarget(e.shiftKey, items) : null;
  if (items.length && !target) return;
  e.preventDefault();
  target?.focus();
}

function CleanupFactsList({
  leadLabel,
  leadId,
  leadValue,
  items,
}: {
  leadLabel: string;
  leadId: string;
  leadValue: ReactNode;
  items: [string, ReactNode, ReactNode][];
}) {
  return (
    <dl className="disk-dialog-facts">
      <dt>{leadLabel}</dt>
      <dd id={leadId}>{leadValue}</dd>
      {items.map(([k, label, value]) => (
        <Fragment key={k}><dt>{label}</dt><dd>{value}</dd></Fragment>
      ))}
    </dl>
  );
}

function estimateNoteText(w: DiskWords, itemsCount: number, expectedBytes: number): string {
  return itemsCount === 0 && expectedBytes === 0 ? w.cleanup.empty : w.cleanup.estimateHint;
}

/* The bytes the plan brings back with the folders with unsaved work the owner chose. */
function chosenBytes(plan: CleanupPlanView, chosen: readonly string[]): number {
  return plan.expectedBytes + (plan.skips ?? []).filter(s => isChoosable(s) && chosen.includes(s.id)).reduce((sum, s) => sum + (s.bytes ?? 0), 0);
}

function CleanupPreviewContent({
  w,
  t,
  language,
  plan,
  stale,
  busy,
  failure,
  titleId,
  descId,
  cancelRef,
  choice,
  onRun,
  onClose,
}: {
  w: DiskWords;
  t: Messages;
  language: Language;
  plan: CleanupPlanView;
  stale: number;
  busy: boolean;
  failure: unknown;
  titleId: string;
  descId: string;
  cancelRef: RefObject<HTMLButtonElement | null>;
  choice: UnsavedChoice;
  onRun: () => void;
  onClose: () => void;
}) {
  const items = candidateRows(w, language, plan);
  const estimateValue = <strong className="disk-metric"><Amount text={gbText(language, w.unit, chosenBytes(plan, choice.chosen))} /></strong>;
  return (
    <>
      <h2 id={titleId}>{w.cleanup.previewTitle}</h2>
      <p className="cb-note">{w.cleanup.scope}</p>
      <p className="cb-note">{w.cleanup.previewSource}</p>
      {stale > 0 && <p key={stale} className="cb-warn" role="status">{w.cleanup.stalePreview}</p>}
      <CleanupFactsList leadLabel={w.cleanup.estimate} leadId={descId} leadValue={estimateValue} items={items} />
      <SkipSection heading={w.cleanup.exclude} w={w} language={language} skips={plan.skips ?? []} choice={choice} busy={busy} />
      <p className="cb-note">{estimateNoteText(w, items.length, plan.expectedBytes)}</p>
      {choice.chosen.length > 0 && <p className="disk-irreversible">{w.cleanup.unsavedEffect}</p>}
      <p className="disk-irreversible">{w.cleanup.effect}</p>
      <FailureAlert t={t} failure={failure} />
      <div className="disk-dialog-acts">
        <button className="btn danger" type="button" disabled={busy} onClick={onRun}>
          {busy ? w.cleanup.running : w.cleanup.run}
        </button>
        <button ref={cancelRef} className="btn ghost" type="button" disabled={busy} onClick={onClose}>
          {w.cleanup.cancel}
        </button>
      </div>
    </>
  );
}

function isPostMeasureUnavailable(result: CleanupResultView): boolean {
  return result.after?.state === 'unavailable' || result.measurement === 'unavailable';
}

function hostStableLine(w: DiskWords, language: Language, host: DiskMeasureView): string {
  if (host.state === 'unavailable' || host.freeBytes === null) return w.hostUnavailableTitle;
  return w.cleanup.hostStable(gbDown(language, w.unit, host.freeBytes));
}

function freedAmountNode(w: DiskWords, language: Language, actualBytes: number | null | undefined): ReactNode {
  if (actualBytes === null || actualBytes === undefined) return w.noReading;
  return <strong className="disk-metric"><Amount text={gbText(language, w.unit, actualBytes)} /></strong>;
}

function CleanupStateWarning({ w, state }: { w: DiskWords; state: CleanupResultView['state'] }) {
  if (state === 'partial') return <p className="cb-warn">{w.cleanup.statePartial}</p>;
  if (state === 'interrupted') return <p className="cb-warn">{w.cleanup.stateInterrupted}</p>;
  return null;
}

function CleanupReportContent({
  w,
  language,
  disk,
  reasons,
  canBudget,
  result,
  titleId,
  amountId,
  titleRef,
  onClose,
}: {
  w: DiskWords;
  language: Language;
  disk: MachineDiskView;
  reasons: DiskReasonView[];
  canBudget: boolean;
  result: CleanupResultView;
  titleId: string;
  amountId: string;
  titleRef: RefObject<HTMLHeadingElement | null>;
  onClose: () => void;
}) {
  const items = releasedRows(w, language, result.released);
  return (
    <>
      <h2 id={titleId} ref={titleRef} tabIndex={-1} aria-describedby={amountId}>{w.cleanup.reportTitle}</h2>
      <p className="cb-note">{w.cleanup.scope}</p>
      <p className="cb-note">{w.cleanup.reportSource}</p>
      <CleanupStateWarning w={w} state={result.state} />
      <CleanupFactsList leadLabel={w.cleanup.actual} leadId={amountId} leadValue={freedAmountNode(w, language, result.actualBytes)} items={items} />
      {isPostMeasureUnavailable(result) && <p className="cb-note">{w.cleanup.afterMeasureUnavailable}</p>}
      <SkipSection heading={w.cleanup.skip} w={w} language={language} skips={result.skips ?? []} />
      <p className="cb-note">{hostStableLine(w, language, disk.measures.host)}</p>
      <p className="cb-note">{w.physicalAfter(gbDown(language, w.unit, disk.budget.usedBytes))}</p>
      <DiskStatusNotice w={w} language={language} disk={disk} reasons={reasons} canBudget={canBudget} isReader={false} inReport />
      <div className="disk-dialog-acts">
        <button className="btn ghost" type="button" onClick={onClose}>{w.cleanup.close}</button>
      </div>
    </>
  );
}

/* #29: destructive confirmation focuses Cancel first, again for each new plan; report focuses its heading with
   aria-describedby freed amount. */
function useCleanupDialogFocus(
  mode: 'preview' | 'report',
  plan: CleanupPlanView | null,
  cancelRef: RefObject<HTMLButtonElement | null>,
  reportTitleRef: RefObject<HTMLHeadingElement | null>,
) {
  useLayoutEffect(() => {
    const target = mode === 'preview' ? cancelRef.current : reportTitleRef.current;
    target?.focus();
  }, [mode, plan, cancelRef, reportTitleRef]);
}

/* While a run disables both buttons, focus rests on the dialog itself, so the trap still holds; when the run ends without a
   report, Cancel takes it back. */
function useFocusWhileBusy(busy: boolean, mode: 'preview' | 'report', boxRef: RefObject<HTMLDivElement | null>, cancelRef: RefObject<HTMLButtonElement | null>) {
  const wasBusy = useRef(false);
  useLayoutEffect(() => {
    if (busy) {
      wasBusy.current = true;
      boxRef.current?.focus();
      return;
    }
    if (!wasBusy.current) return;
    wasBusy.current = false;
    if (mode === 'preview') cancelRef.current?.focus();
  }, [busy, mode, boxRef, cancelRef]);
}

function useEscapeWhenIdle(busy: boolean, onClose: () => void) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!busy && takeEscape(e)) onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [busy, onClose]);
}

function onBackdropPointerDown(e: ReactPointerEvent<HTMLDivElement>, busy: boolean, onClose: () => void) {
  if (!busy && e.target === e.currentTarget) onClose();
}

function CleanupModal({
  mode,
  w,
  t,
  language,
  disk,
  reasons,
  canBudget,
  plan,
  result,
  stale,
  busy,
  failure,
  choice,
  onRun,
  onClose,
}: {
  mode: 'preview' | 'report';
  w: DiskWords;
  t: Messages;
  language: Language;
  disk: MachineDiskView;
  reasons: DiskReasonView[];
  canBudget: boolean;
  plan: CleanupPlanView | null;
  result: CleanupResultView | null;
  stale: number;
  busy: boolean;
  failure: unknown;
  choice: UnsavedChoice;
  onRun: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  const amountId = useId();
  const boxRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const reportTitleRef = useRef<HTMLHeadingElement>(null);

  useCleanupDialogFocus(mode, plan, cancelRef, reportTitleRef);
  useFocusWhileBusy(busy, mode, boxRef, cancelRef);
  useEscapeWhenIdle(busy, onClose);

  const isPreview = mode === 'preview';
  return createPortal(
    <div className="dialog-back" onPointerDown={e => onBackdropPointerDown(e, busy, onClose)}>
      <div
        ref={boxRef}
        tabIndex={-1}
        className="dialog disk-cleanup-dialog"
        role={isPreview ? 'alertdialog' : 'dialog'}
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={isPreview ? amountId : undefined}
        onKeyDown={e => trapDialogTab(e, boxRef.current)}
      >
        {isPreview && plan ? (
          <CleanupPreviewContent
            w={w}
            t={t}
            language={language}
            plan={plan}
            stale={stale}
            busy={busy}
            failure={failure}
            titleId={titleId}
            descId={amountId}
            cancelRef={cancelRef}
            choice={choice}
            onRun={onRun}
            onClose={onClose}
          />
        ) : result ? (
          <CleanupReportContent
            w={w}
            language={language}
            disk={disk}
            reasons={reasons}
            canBudget={canBudget}
            result={result}
            titleId={titleId}
            amountId={amountId}
            titleRef={reportTitleRef}
            onClose={onClose}
          />
        ) : null}
      </div>
    </div>,
    document.body,
  );
}

const unwrapPlan = (res: { plan?: CleanupPlanView } | CleanupPlanView): CleanupPlanView =>
  'plan' in res && res.plan ? res.plan : (res as CleanupPlanView);

const unwrapResult = (res: { result?: CleanupResultView } | CleanupResultView): CleanupResultView =>
  'result' in res && res.result ? res.result : (res as CleanupResultView);

function fetchCleanupPlan(machineId: string): Promise<CleanupPlanView> {
  return api.post<{ plan?: CleanupPlanView } | CleanupPlanView>(`/api/machines/${machineId}/disk-cleanup/preview`).then(unwrapPlan);
}

/* The plan the owner saw and, only where the owner chose any, the folders with unsaved work to remove anyway (#2489). */
function postCleanupRun(machineId: string, plan: CleanupPlanView, chosen: readonly string[]): Promise<CleanupResultView> {
  const body = plan.at ? { previewAt: plan.at, ...(chosen.length ? { unsaved: [...chosen] } : {}) } : undefined;
  return api.post<{ result?: CleanupResultView } | CleanupResultView>(`/api/machines/${machineId}/disk-cleanup`, body).then(unwrapResult);
}

function recoverStalePlan(err: unknown, machineId: string): Promise<CleanupPlanView | null> {
  if (!(err instanceof ApiFailure) || err.status !== 409) return Promise.resolve(null);
  return fetchCleanupPlan(machineId).catch(() => null);
}

function useCleanupPreview(machineId: string, onPlan: (plan: CleanupPlanView) => void) {
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [previewError, setPreviewError] = useState<unknown>(null);

  const openPreview = async () => {
    if (loadingPreview) return;
    setLoadingPreview(true);
    setPreviewError(null);
    try {
      onPlan(await fetchCleanupPlan(machineId));
    } catch (err) {
      setPreviewError(err);
    } finally {
      setLoadingPreview(false);
    }
  };

  return { loadingPreview, previewError, openPreview };
}

function useCleanupExecution(
  machineId: string,
  plan: CleanupPlanView | null,
  chosen: readonly string[],
  refresh: () => Promise<void>,
  onCleaned: () => void,
  onSuccess: (res: CleanupResultView) => void,
  onStale: (fresh: CleanupPlanView) => void,
) {
  const [running, setRunning] = useState(false);
  const [runError, setRunError] = useState<unknown>(null);

  const runCleanup = async () => {
    if (running || !plan) return;
    setRunning(true);
    setRunError(null);
    try {
      const res = await postCleanupRun(machineId, plan, chosen);
      await refresh();
      onCleaned();
      onSuccess(res);
    } catch (err) {
      const fresh = await recoverStalePlan(err, machineId);
      if (fresh) onStale(fresh);
      else setRunError(err);
    } finally {
      setRunning(false);
    }
  };

  return { running, runError, clearRunError: () => setRunError(null), runCleanup };
}

function CleanupBlock({
  w,
  t,
  language,
  machineId,
  disk,
  reasons,
  canBudget,
  refresh,
  onCleaned,
}: {
  w: DiskWords;
  t: Messages;
  language: Language;
  machineId: string;
  disk: MachineDiskView;
  reasons: DiskReasonView[];
  canBudget: boolean;
  refresh: () => Promise<void>;
  onCleaned: () => void;
}) {
  const [mode, setMode] = useState<'preview' | 'report' | null>(null);
  const [plan, setPlan] = useState<CleanupPlanView | null>(null);
  const [result, setResult] = useState<CleanupResultView | null>(null);
  const [stale, setStale] = useState(0);
  /* The folders with unsaved work the owner chose to remove anyway; a new plan starts with none. */
  const [chosen, setChosen] = useState<string[]>([]);
  const choice: UnsavedChoice = { chosen, toggle: id => setChosen(now => (now.includes(id) ? now.filter(one => one !== id) : [...now, id])) };
  const previewBtnRef = useRef<HTMLButtonElement>(null);

  const exec = useCleanupExecution(
    machineId,
    plan,
    chosen,
    refresh,
    onCleaned,
    res => {
      setResult(res);
      setMode('report');
    },
    fresh => {
      setPlan(fresh);
      setChosen([]);
      setStale(n => n + 1);
    },
  );

  const preview = useCleanupPreview(machineId, nextPlan => {
    setPlan(nextPlan);
    setChosen([]);
    setResult(null);
    setStale(0);
    exec.clearRunError();
    setMode('preview');
  });

  const closeModal = () => {
    setMode(null);
    exec.clearRunError();
    setStale(0);
    previewBtnRef.current?.focus();
  };

  const action = (
    <button ref={previewBtnRef} className="btn" type="button" disabled={preview.loadingPreview} onClick={() => void preview.openPreview()}>
      {preview.loadingPreview ? w.cleanup.previewLoading : w.cleanup.previewAction}
    </button>
  );

  return (
    <>
      <Block wide title={w.cleanup.title} actions={action}>
        <p className="cb-note">{w.cleanup.hint}</p>
        <FailureAlert t={t} failure={preview.previewError} />
      </Block>
      {mode && (
        <CleanupModal
          mode={mode}
          w={w}
          t={t}
          language={language}
          disk={disk}
          reasons={reasons}
          canBudget={canBudget}
          plan={plan}
          result={result}
          stale={stale}
          busy={exec.running}
          failure={exec.runError}
          choice={choice}
          onRun={() => void exec.runCleanup()}
          onClose={closeModal}
        />
      )}
    </>
  );
}

function OfflineDiskSection({ w }: { w: DiskWords }) {
  return (
    <div className="cb-blocks cb-disk-section">
      <Block wide title={w.section}>
        <p role="status"><strong>{w.unavailable}</strong></p>
        <p className="cb-note">{w.unavailableHint}</p>
      </Block>
    </div>
  );
}

function OwnerTailBlocks({
  w,
  t,
  language,
  machineId,
  disk,
  rights,
  reasons,
  refresh,
  onCleaned,
}: {
  w: DiskWords;
  t: Messages;
  language: Language;
  machineId: string;
  disk: MachineDiskView;
  rights: DiskRights;
  reasons: DiskReasonView[];
  refresh: () => Promise<void>;
  onCleaned: () => void;
}) {
  if (rights.isReader) return null;
  const areas = disk.fileAreas ?? [];
  return (
    <>
      {areas.length > 0 && <FileAreasBlock w={w} language={language} areas={areas} />}
      {rights.canClean && (
        <CleanupBlock
          w={w}
          t={t}
          language={language}
          machineId={machineId}
          disk={disk}
          reasons={reasons}
          canBudget={rights.canBudget}
          refresh={refresh}
          onCleaned={onCleaned}
        />
      )}
    </>
  );
}

function OnlineDiskSection({
  w,
  t,
  language,
  row,
  me,
  disk,
  refresh,
}: {
  w: DiskWords;
  t: Messages;
  language: Language;
  row: MachineRow;
  me: Me;
  disk: MachineDiskView;
  refresh: () => Promise<void>;
}) {
  const [cleanupDone, setCleanupDone] = useState(false);
  const [announcement, setAnnouncement] = useState('');
  const rights = resolveRights(disk, row, me);
  const reasons = diskReasons(disk);

  return (
    <div className="cb-blocks cb-disk-section">
      {rights.isReader && <p className="cb-disk-reader wide">{w.reader}</p>}
      <DiskStatusNotice w={w} language={language} disk={disk} reasons={reasons} canBudget={rights.canBudget} isReader={rights.isReader} />
      <HostDiskBlock
        w={w}
        t={t}
        language={language}
        machineId={row.id}
        measure={disk.measures.host}
        reasons={reasons}
        reserveBytes={disk.hostReserveBytes}
        canMeasure={rights.canMeasure}
        refresh={refresh}
        onAnnounce={setAnnouncement}
      />
      <VmDiskBlock w={w} language={language} measure={disk.measures.dockerVm} reasons={reasons} />
      <QuotaBlock
        w={w}
        t={t}
        language={language}
        machineId={row.id}
        budget={disk.budget}
        maxBytes={budgetMax(disk)}
        reasons={reasons}
        canBudget={rights.canBudget}
        cleanupDone={cleanupDone}
        refresh={refresh}
        onAnnounce={setAnnouncement}
      />
      <UsageBlock w={w} language={language} me={me} budget={disk.budget} isReader={rights.isReader} />
      <OwnerTailBlocks
        w={w}
        t={t}
        language={language}
        machineId={row.id}
        disk={disk}
        rights={rights}
        reasons={reasons}
        refresh={refresh}
        onCleaned={() => setCleanupDone(true)}
      />
      {announcement && createPortal(<div className="sr" aria-live="polite" aria-atomic="true">{announcement}</div>, document.body)}
    </div>
  );
}

export function MachineDiskResources({ row, me, refresh }: { row: MachineRow; me: Me; refresh: () => Promise<void> }) {
  const t = useT();
  const { language } = useLanguage();
  const w = t.machines.diskResources;
  const disk = resolveMachineDisk(row, me);

  if (!disk) return null;
  if (!row.online) return <OfflineDiskSection w={w} />;
  return <OnlineDiskSection w={w} t={t} language={language} row={row} me={me} disk={disk} refresh={refresh} />;
}
