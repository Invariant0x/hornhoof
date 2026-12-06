import type { DiskReport } from '@hornhoof/protocol';
import { Fragment, useEffect, useId, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { ApiFailure, api } from '../api';
import { errorText, useLanguage, useT, type Language, type Messages } from '../i18n';
import type { MachineRow } from '../screens/machine-rows';
import type {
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
const BUDGET_OPTIONS = [10 * DISK_GB, 20 * DISK_GB] as const;

type DiskWords = Messages['machines']['diskResources'];
type DiskReportWithMachine = DiskReport & {
  machine?: Omit<MachineDiskView, 'fileAreas' | 'permissions' | 'viewOnly'> | null;
};
type DiskRights = { canBudget: boolean; canMeasure: boolean; canClean: boolean; isReader: boolean };
type MeterTone = 'normal' | 'warn' | 'stop';
type NoticeTone = 'normal' | 'warning' | 'blocked' | 'neutral';

const gbText = (language: Language, unit: string, bytes: number): string =>
  `${diskGigabytes(language, bytes)}\u00A0${unit}`;

function Amount({ text }: { text: string }) {
  return <bdi className="disk-amount" dir="ltr">{text}</bdi>;
}

function DiskMeter({ used, tone }: { used: number; tone: MeterTone }) {
  const cls = tone === 'stop' ? 'cb-bar stop' : tone === 'warn' ? 'cb-bar warn' : 'cb-bar';
  const clamped = Math.min(1, Math.max(0, used));
  return <span className={cls} aria-hidden="true"><i style={{ inlineSize: `${percent(clamped)}%` }} /></span>;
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

function defaultActRight(row: MachineRow, me: Me): boolean {
  if (me.person.isOwner || me.canDecideCompany) return true;
  return Boolean(row.owner && row.owner.id === me.person.id);
}

function resolveRights(disk: MachineDiskView, row: MachineRow, me: Me): DiskRights {
  const act = defaultActRight(row, me);
  const base = disk.permissions ? explicitRights(disk.permissions) : { canBudget: act, canMeasure: act, canClean: act };
  const anyRight = base.canBudget || base.canMeasure || base.canClean;
  const isReader = Boolean(disk.viewOnly || (!anyRight && !act && !row.diskUse));
  return isReader ? { canBudget: false, canMeasure: false, canClean: false, isReader: true } : { ...base, isReader: false };
}

function mergeBudgetUsage(base: MachineDiskView['budget'], use: DiskUseView | null, physical: MachineDiskView['physical']): MachineDiskView['budget'] {
  return {
    ...base,
    sharedBytes: base.sharedBytes ?? use?.sharedBytes ?? physical?.sharedBytes,
    unattributedBytes: base.unattributedBytes ?? use?.unattributedBytes ?? physical?.unattributedBytes,
    byCompany: base.byCompany ?? use?.byCompany ?? physical?.byCompany,
    installations: base.installations ?? use?.installations,
    growth: base.growth !== undefined ? base.growth : use?.growth,
    partial: base.partial ?? use?.partial,
  };
}

function fallbackAreas(disk: MachineDiskView, row: MachineRow, me: Me): DiskFileAreaView[] {
  if (disk.fileAreas) return disk.fileAreas;
  const store = row.fileStore;
  if (!store || store.areaBytes <= 0) return [];
  return [{ id: store.id, name: me.company.name, usedBytes: store.usedBytes, limitBytes: store.areaBytes }];
}

function resolveMachineDisk(row: MachineRow, me: Me): MachineDiskView | null {
  const fromReport = (row.load?.disk as DiskReportWithMachine | undefined)?.machine ?? null;
  const raw = row.disk ?? (fromReport ? { ...fromReport } : null);
  if (!raw) return null;
  const budget = mergeBudgetUsage(raw.budget, row.diskUse ?? null, raw.physical);
  return { ...raw, budget, fileAreas: fallbackAreas(raw, row, me) };
}

export function diskAdmissionTrouble(row: MachineRow): boolean {
  if (!row.online) return false;
  const fromReport = (row.load?.disk as DiskReportWithMachine | undefined)?.machine ?? null;
  const admission = (row.disk ?? fromReport)?.admission;
  if (!admission) return false;
  return [admission.turn, admission.light, admission.heavy].some(a => a.status !== 'allowed');
}

function collectReasons(admission: MachineDiskView['admission']): DiskReasonView[] {
  const map = new Map<string, DiskReasonView>();
  for (const group of [admission.heavy, admission.light, admission.turn]) {
    for (const r of group.reasons) {
      const key = `${r.code}:${r.scope}`;
      const prev = map.get(key);
      if (!prev || (prev.effect !== 'stop' && r.effect === 'stop')) map.set(key, r);
    }
  }
  return [...map.values()];
}

function resumeAmount(language: Language, unit: string, resume: DiskResumeView): string | null {
  if ('freeAtLeastBytes' in resume) return gbText(language, unit, resume.freeAtLeastBytes);
  if ('usedAtMostBytes' in resume) return gbText(language, unit, resume.usedAtMostBytes);
  return null;
}

function actualOrNoReading(w: DiskWords, language: Language, bytes: number | null): string {
  return bytes === null ? w.noReading : gbText(language, w.unit, bytes);
}

const REASON_FORMATTERS: Record<DiskReasonCode, (w: DiskWords, language: Language, r: DiskReasonView) => string> = {
  host_reserve: (w, lang, r) => {
    const fn = r.effect === 'stop' ? w.stopHost : w.warnHost;
    return fn(actualOrNoReading(w, lang, r.actualBytes), gbText(lang, w.unit, r.thresholdBytes), resumeAmount(lang, w.unit, r.resume));
  },
  vm_threshold: (w, lang, r) => {
    const fn = r.effect === 'stop' ? w.stopVm : w.warnVm;
    return fn(actualOrNoReading(w, lang, r.actualBytes), gbText(lang, w.unit, r.thresholdBytes), resumeAmount(lang, w.unit, r.resume));
  },
  budget_exhausted: (w, lang, r) => {
    const fn = r.effect === 'stop' ? w.stopQuota : w.warnQuota;
    return fn(actualOrNoReading(w, lang, r.actualBytes), gbText(lang, w.unit, r.thresholdBytes), resumeAmount(lang, w.unit, r.resume));
  },
  measure_unavailable: (w, _lang, r) => (r.scope === 'dockerVm' ? w.vmUnknownHint : w.hostUnknownHint),
  measure_expired: (w, lang, r) => {
    const fn = r.scope === 'dockerVm' ? w.expiredVmHint : w.expiredHostHint;
    return fn(actualOrNoReading(w, lang, r.actualBytes), clock(lang, r.measuredAt ?? null));
  },
};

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

function noticeTone(reasons: DiskReasonView[]): NoticeTone {
  if (!reasons.length) return 'normal';
  if (reasons.some(r => r.effect === 'stop')) return 'blocked';
  if (reasons.every(r => r.code === 'measure_unavailable' && r.scope === 'host')) return 'neutral';
  return 'warning';
}

function noticeHeading(w: DiskWords, tone: NoticeTone): string {
  const headings: Record<NoticeTone, string> = {
    normal: w.normal,
    warning: w.warning,
    blocked: w.stopped,
    neutral: w.hostUnavailableTitle,
  };
  return headings[tone];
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
  const tone = noticeTone(reasons);
  const canRaise = canBudget && disk.budget.limitBytes < 20 * DISK_GB;
  const lines = reasons.length ? reasons.map(r => REASON_FORMATTERS[r.code](w, language, r)) : [w.normalHint];
  const remedies = remedyLines(w, reasons, canRaise, isReader);
  const cls = inReport ? `cb-disk-notice ${tone}` : `cb-disk-notice ${tone} wide`;
  return (
    <div className={cls} role={inReport ? undefined : 'status'}>
      <p><strong>{noticeHeading(w, tone)}</strong></p>
      {lines.map((line, i) => <p key={`r-${i}`}>{line}</p>)}
      {remedies.map((line, i) => <p key={`m-${i}`}>{line}</p>)}
    </div>
  );
}

function measureUsedNode(w: DiskWords, language: Language, m: DiskMeasureView): ReactNode {
  if (m.state === 'unavailable' || m.totalBytes === null || m.freeBytes === null) return w.noReading;
  return <Amount text={gbText(language, w.unit, Math.max(0, m.totalBytes - m.freeBytes))} />;
}

function measureFreeNode(w: DiskWords, language: Language, m: DiskMeasureView): ReactNode {
  if (m.state === 'unavailable' || m.freeBytes === null) return w.noReading;
  const value = <Amount text={gbText(language, w.unit, m.freeBytes)} />;
  if (m.state !== 'expired') return value;
  return <>{value} <span className="muted">{w.outdatedMark(clock(language, m.measuredAt))}</span></>;
}

function HostDiskBlock({
  w,
  t,
  language,
  machineId,
  measure,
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
  reserveBytes: number;
  canMeasure: boolean;
  refresh: () => Promise<void>;
  onAnnounce: (msg: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [refreshed, setRefreshed] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const btnRef = useRef<HTMLButtonElement>(null);
  const restoreFocus = useRef(false);

  useEffect(() => {
    if (!busy && restoreFocus.current) {
      restoreFocus.current = false;
      btnRef.current?.focus();
    }
  }, [busy]);

  const onRefresh = async () => {
    if (busy) return;
    setBusy(true);
    setFailure(null);
    restoreFocus.current = true;
    try {
      await api.post(`/api/machines/${machineId}/disk-measure`);
      await refresh();
      setRefreshed(true);
      onAnnounce(w.refreshHost);
    } catch (err) {
      setFailure(err);
    } finally {
      setBusy(false);
    }
  };

  const action = canMeasure ? (
    <button ref={btnRef} className="act" type="button" disabled={busy} onClick={() => void onRefresh()}>
      {busy ? w.refreshingHost : w.refreshHost}
    </button>
  ) : undefined;

  const rows: Row[] = [
    ['used', w.used, measureUsedNode(w, language, measure)],
    ['available', w.available, measureFreeNode(w, language, measure)],
    ['reserve', w.reserve, <><Amount text={gbText(language, w.unit, reserveBytes)} /> <span className="muted">{w.reserveHint}</span></>],
  ];

  return (
    <Block title={w.host} actions={action}>
      <Rows rows={rows} />
      <p className="cb-note">{w.hostHint}</p>
      {measure.state === 'unavailable' && measure.why && <p className="cb-note">{measure.why}</p>}
      {refreshed && measure.state !== 'unavailable' && measure.freeBytes !== null && (
        <p className="cb-note" role="status">{w.hostRefreshed(gbText(language, w.unit, measure.freeBytes))}</p>
      )}
      {failure !== null && <p className="alert" role="alert">{errorText(t, failure)}</p>}
    </Block>
  );
}

function VmDiskBlock({ w, language, measure }: { w: DiskWords; language: Language; measure: DiskMeasureView }) {
  const rows: Row[] = [
    ['used', w.used, measureUsedNode(w, language, measure)],
    ['available', w.available, measureFreeNode(w, language, measure)],
  ];
  return (
    <Block title={w.vm}>
      <Rows rows={rows} />
      <p className="cb-note">{w.vmHint}</p>
      {measure.state === 'unavailable' && measure.why && <p className="cb-note">{measure.why}</p>}
    </Block>
  );
}

function budgetMeterTone(budget: MachineDiskView['budget'], reasons: DiskReasonView[]): MeterTone {
  const reason = reasons.find(r => r.code === 'budget_exhausted');
  if (reason) return reason.effect === 'stop' ? 'stop' : 'warn';
  const total = budget.usedBytes + budget.reservedBytes;
  if (budget.limitBytes > 0 && total >= budget.limitBytes) return 'stop';
  return budget.limitBytes > 0 && total / budget.limitBytes >= 0.9 ? 'warn' : 'normal';
}

function budgetUsedLine(w: DiskWords, language: Language, budget: MachineDiskView['budget']): string {
  const used = gbText(language, w.unit, budget.usedBytes);
  const limit = gbText(language, w.unit, budget.limitBytes);
  if (budget.reservedBytes > 0) return w.ofWithReserved(used, gbText(language, w.unit, budget.reservedBytes), limit);
  return w.of(used, limit);
}

function QuotaBlock({
  w,
  t,
  language,
  machineId,
  budget,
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
  reasons: DiskReasonView[];
  canBudget: boolean;
  cleanupDone: boolean;
  refresh: () => Promise<void>;
  onAnnounce: (msg: string) => void;
}) {
  const selectId = useId();
  const errorId = useId();
  const [draft, setDraft] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const saveRef = useRef<HTMLButtonElement>(null);
  const restoreFocus = useRef(false);

  useEffect(() => {
    if (!busy && restoreFocus.current) {
      restoreFocus.current = false;
      saveRef.current?.focus();
    }
  }, [busy]);

  const chosen = draft ?? budget.limitBytes;
  const total = budget.usedBytes + budget.reservedBytes;
  const ratio = budget.limitBytes > 0 ? total / budget.limitBytes : 0;
  const tone = budgetMeterTone(budget, reasons);

  const onSave = async () => {
    if (busy) return;
    setBusy(true);
    setFailure(null);
    setSaved(false);
    restoreFocus.current = true;
    try {
      await api.patch(`/api/machines/${machineId}/disk-budget`, { limitBytes: chosen });
      await refresh();
      setDraft(null);
      setSaved(true);
      onAnnounce(w.saved);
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
        <DiskMeter used={ratio} tone={tone} />
      </span>,
    ],
    canBudget && [
      'new-budget',
      <label htmlFor={selectId}>{w.newQuota}</label>,
      <div className="field disk-budget-field">
        <div className="disk-budget-form">
          <span className="cb-select">
            <select
              id={selectId}
              value={String(chosen)}
              disabled={busy}
              aria-invalid={failure !== null ? 'true' : undefined}
              aria-describedby={failure !== null ? errorId : undefined}
              onChange={e => {
                setDraft(Number(e.target.value));
                setFailure(null);
                setSaved(false);
              }}
            >
              {BUDGET_OPTIONS.map(opt => (
                <option key={opt} value={String(opt)}>{gbText(language, w.unit, opt)}</option>
              ))}
            </select>
          </span>
          <button ref={saveRef} className="btn" type="button" disabled={busy} onClick={() => void onSave()}>
            {busy ? w.saving : w.save}
          </button>
        </div>
        {failure !== null && <p id={errorId} className="bad" role="alert">{errorText(t, failure)}</p>}
      </div>,
    ],
  ];

  return (
    <Block wide title={w.quota}>
      <p className="cb-note">{w.quotaHint}</p>
      <Rows rows={rows} />
      <p className="cb-note">{w.physical}</p>
      {cleanupDone && <p className="cb-note">{w.physicalAfter(gbText(language, w.unit, budget.usedBytes))}</p>}
      {saved && <p className="cb-note" role="status">{w.saved}</p>}
    </Block>
  );
}

function companyRowName(entry: DiskCompanyUsageView, me: Me, w: DiskWords): string {
  if (entry.companyName) return entry.companyName;
  if (entry.companyId && entry.companyId === me.company.id) return me.company.name;
  return entry.companyId ? w.otherCompany : w.thisCompany;
}

function sumCompanyRows(entries: DiskCompanyUsageView[], me: Me, w: DiskWords): [string, ReactNode, number][] {
  const sums = new Map<string, { label: string; bytes: number }>();
  for (const item of entries) {
    const key = item.companyId ?? item.companyName ?? 'self';
    const prev = sums.get(key);
    const label = prev?.label ?? companyRowName(item, me, w);
    sums.set(key, { label, bytes: (prev?.bytes ?? 0) + item.bytes });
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

function GrowthNote({ w, language, me, growth }: { w: DiskWords; language: Language; me: Me; growth: DiskGrowthView }) {
  const company = growth.companyName ?? (growth.companyId === me.company.id ? me.company.name : w.thisCompany);
  const kind = w.kinds[growth.kind] ?? growth.kind;
  const sign = growth.deltaBytes >= 0 ? '+' : '-';
  const delta = `${sign}${gbText(language, w.unit, Math.abs(growth.deltaBytes))}`;
  return <p className="cb-note">{w.growth(company, kind, delta)}</p>;
}

function UsageBlock({ w, language, me, budget, isReader }: { w: DiskWords; language: Language; me: Me; budget: MachineDiskView['budget']; isReader: boolean }) {
  const tail = isReader ? [] : sharedTailRows(w, budget);
  const instRows: Row[] = isReader
    ? []
    : (budget.installations ?? []).map(i => [`inst-${i.id}`, <bdi>{i.name}</bdi>, <Amount text={gbText(language, w.unit, i.bytes)} />]);
  const mainRows: Row[] = [
    ['all', w.all, <strong className="disk-metric"><Amount text={gbText(language, w.unit, budget.usedBytes)} /></strong>],
    ...instRows,
    ...tail.map(([k, label, bytes]): Row => [k, label, <Amount text={gbText(language, w.unit, bytes)} />]),
  ];
  const byCompany = !isReader && budget.byCompany?.length ? [...sumCompanyRows(budget.byCompany, me, w), ...tail] : [];
  const byKind = !isReader && budget.byCompany?.length ? [...sumKindRows(budget.byCompany, w), ...tail] : [];

  return (
    <Block wide title={w.total}>
      <Rows rows={mainRows} />
      <p className="cb-note">{w.physical}</p>
      {!isReader && budget.sharedBytes !== undefined && <p className="cb-note">{w.sharedHint}</p>}
      {!isReader && budget.unattributedBytes !== undefined && <p className="cb-note">{w.unattributedHint}</p>}
      {budget.partial && <p className="cb-note">{w.partialHint}</p>}
      {byCompany.length > 0 && (
        <div className="disk-breakdowns">
          <BreakdownSection title={w.byCompany} language={language} unit={w.unit} rows={byCompany} />
          <BreakdownSection title={w.byType} language={language} unit={w.unit} rows={byKind} />
        </div>
      )}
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

function candidateRows(w: DiskWords, language: Language, plan: CleanupPlanView): [string, ReactNode, ReactNode][] {
  if (plan.take?.length) {
    return plan.take.map((item, i) => [
      `${item.id}-${i}`,
      item.label ?? (item.kind ? w.cleanup.candidateKinds[item.kind] : undefined) ?? item.id,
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
    const label = entry.label ?? (entry.kind ? w.cleanup.doneKinds[entry.kind] : undefined) ?? entry.id;
    return [`${entry.id}-${i}`, label, <Amount text={gbText(language, w.unit, entry.bytes)} />];
  });
}

function skipItemLabel(w: DiskWords, item: CleanupSkipItem): ReactNode {
  const mapped = w.cleanup.skipItems[item.reason];
  if (mapped) return mapped;
  const raw = item.id ?? item.object ?? item.reason;
  return <bdi>{raw}</bdi>;
}

function SkipSection({ heading, w, language, skips }: { heading: string; w: DiskWords; language: Language; skips: CleanupSkipItem[] }) {
  if (!skips.length) return null;
  return (
    <>
      <h3>{heading}</h3>
      <dl className="disk-skip-facts">
        {skips.map((s, i) => (
          <Fragment key={`${s.id ?? s.object ?? s.reason}-${s.reason}-${i}`}>
            <dt>{skipItemLabel(w, s)}</dt>
            <dd>
              {s.bytes !== undefined && <Amount text={gbText(language, w.unit, s.bytes)} />}
              <span className="muted">{w.cleanup.skipReasons[s.reason] ?? s.reason}</span>
            </dd>
          </Fragment>
        ))}
      </dl>
    </>
  );
}

function trapDialogTab(e: ReactKeyboardEvent<HTMLDivElement>, box: HTMLDivElement | null) {
  if (e.key !== 'Tab' || !box) return;
  const buttons = [...box.querySelectorAll<HTMLElement>('button:not(:disabled)')];
  if (!buttons.length) return;
  const first = buttons[0]!;
  const last = buttons[buttons.length - 1]!;
  if (!e.shiftKey && document.activeElement === last) {
    e.preventDefault();
    first.focus();
  } else if (e.shiftKey && document.activeElement === first) {
    e.preventDefault();
    last.focus();
  }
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
  onRun,
  onClose,
}: {
  w: DiskWords;
  t: Messages;
  language: Language;
  plan: CleanupPlanView;
  stale: boolean;
  busy: boolean;
  failure: unknown;
  titleId: string;
  descId: string;
  cancelRef: React.RefObject<HTMLButtonElement | null>;
  onRun: () => void;
  onClose: () => void;
}) {
  const items = candidateRows(w, language, plan);
  return (
    <>
      <h2 id={titleId}>{w.cleanup.previewTitle}</h2>
      <p className="cb-note">{w.cleanup.scope}</p>
      <p className="cb-note">{w.cleanup.previewSource}</p>
      {stale && <p className="cb-warn" role="status">{w.cleanup.stalePreview}</p>}
      <dl className="disk-dialog-facts">
        <dt>{w.cleanup.estimate}</dt>
        <dd id={descId}><strong className="disk-metric"><Amount text={gbText(language, w.unit, plan.expectedBytes)} /></strong></dd>
        {items.map(([k, label, value]) => (
          <Fragment key={k}><dt>{label}</dt><dd>{value}</dd></Fragment>
        ))}
      </dl>
      <SkipSection heading={w.cleanup.exclude} w={w} language={language} skips={plan.skips ?? []} />
      {items.length === 0 && plan.expectedBytes === 0 ? (
        <p className="cb-note">{w.cleanup.empty}</p>
      ) : (
        <p className="cb-note">{w.cleanup.estimateHint}</p>
      )}
      <p className="disk-irreversible">{w.cleanup.effect}</p>
      {failure !== null && <p className="alert" role="alert">{errorText(t, failure)}</p>}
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
  titleRef: React.RefObject<HTMLHeadingElement | null>;
  onClose: () => void;
}) {
  const items = releasedRows(w, language, result.released);
  const hostFree = disk.measures.host.state === 'unavailable' || disk.measures.host.freeBytes === null
    ? null
    : gbText(language, w.unit, disk.measures.host.freeBytes);
  const freedNode = result.actualBytes === null || result.actualBytes === undefined
    ? w.noReading
    : <strong className="disk-metric"><Amount text={gbText(language, w.unit, result.actualBytes)} /></strong>;

  return (
    <>
      <h2 id={titleId} ref={titleRef} tabIndex={-1} aria-describedby={amountId}>{w.cleanup.reportTitle}</h2>
      <p className="cb-note">{w.cleanup.scope}</p>
      <p className="cb-note">{w.cleanup.reportSource}</p>
      {result.state === 'partial' && <p className="cb-warn">{w.cleanup.statePartial}</p>}
      {result.state === 'interrupted' && <p className="cb-warn">{w.cleanup.stateInterrupted}</p>}
      <dl className="disk-dialog-facts">
        <dt>{w.cleanup.actual}</dt>
        <dd id={amountId}>{freedNode}</dd>
        {items.map(([k, label, value]) => (
          <Fragment key={k}><dt>{label}</dt><dd>{value}</dd></Fragment>
        ))}
      </dl>
      {isPostMeasureUnavailable(result) && <p className="cb-note">{w.cleanup.afterMeasureUnavailable}</p>}
      <SkipSection heading={w.cleanup.skip} w={w} language={language} skips={result.skips ?? []} />
      <p className="cb-note">{hostFree === null ? w.hostUnavailableTitle : w.cleanup.hostStable(hostFree)}</p>
      <p className="cb-note">{w.physicalAfter(gbText(language, w.unit, disk.budget.usedBytes))}</p>
      <DiskStatusNotice w={w} language={language} disk={disk} reasons={reasons} canBudget={canBudget} isReader={false} inReport />
      <div className="disk-dialog-acts">
        <button className="btn ghost" type="button" onClick={onClose}>{w.cleanup.close}</button>
      </div>
    </>
  );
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
  stale: boolean;
  busy: boolean;
  failure: unknown;
  onRun: () => void;
  onClose: () => void;
}) {
  const titleId = useId();
  const amountId = useId();
  const boxRef = useRef<HTMLDivElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const reportTitleRef = useRef<HTMLHeadingElement>(null);

  /* #29: destructive confirmation focuses Cancel first; report focuses its heading with aria-describedby freed amount. */
  useEffect(() => {
    if (mode === 'preview') cancelRef.current?.focus();
    else reportTitleRef.current?.focus();
  }, [mode, stale]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!busy && takeEscape(e)) onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [busy, onClose]);

  const isPreview = mode === 'preview';
  return createPortal(
    <div className="dialog-back" onPointerDown={e => !busy && e.target === e.currentTarget && onClose()}>
      <div
        ref={boxRef}
        className="dialog disk-cleanup-dialog"
        role={isPreview ? 'alertdialog' : 'dialog'}
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={isPreview ? amountId : undefined}
        onKeyDown={e => trapDialogTab(e, boxRef.current)}
      >
        {isPreview && plan && (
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
            onRun={onRun}
            onClose={onClose}
          />
        )}
        {!isPreview && result && (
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
        )}
      </div>
    </div>,
    document.body,
  );
}

const unwrapPlan = (res: { plan?: CleanupPlanView } | CleanupPlanView): CleanupPlanView =>
  'plan' in res && res.plan ? res.plan : (res as CleanupPlanView);

const unwrapResult = (res: { result?: CleanupResultView } | CleanupResultView): CleanupResultView =>
  'result' in res && res.result ? res.result : (res as CleanupResultView);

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
  const [loadingPreview, setLoadingPreview] = useState(false);
  const [previewError, setPreviewError] = useState<unknown>(null);
  const [mode, setMode] = useState<'preview' | 'report' | null>(null);
  const [plan, setPlan] = useState<CleanupPlanView | null>(null);
  const [result, setResult] = useState<CleanupResultView | null>(null);
  const [stale, setStale] = useState(false);
  const [running, setRunning] = useState(false);
  const [runError, setRunError] = useState<unknown>(null);
  const previewBtnRef = useRef<HTMLButtonElement>(null);

  const closeModal = () => {
    setMode(null);
    setRunError(null);
    setStale(false);
    previewBtnRef.current?.focus();
  };

  const openPreview = async () => {
    if (loadingPreview) return;
    setLoadingPreview(true);
    setPreviewError(null);
    try {
      const res = await api.post<{ plan?: CleanupPlanView } | CleanupPlanView>(`/api/machines/${machineId}/disk-cleanup/preview`);
      setPlan(unwrapPlan(res));
      setResult(null);
      setStale(false);
      setRunError(null);
      setMode('preview');
    } catch (err) {
      setPreviewError(err);
    } finally {
      setLoadingPreview(false);
    }
  };

  const runCleanup = async () => {
    if (running || !plan) return;
    setRunning(true);
    setRunError(null);
    try {
      const body = plan.at ? { previewAt: plan.at } : undefined;
      const res = await api.post<{ result?: CleanupResultView } | CleanupResultView>(`/api/machines/${machineId}/disk-cleanup`, body);
      setResult(unwrapResult(res));
      await refresh();
      onCleaned();
      setMode('report');
    } catch (err) {
      if (err instanceof ApiFailure && err.status === 409) {
        const fresh = await api.post<{ plan?: CleanupPlanView } | CleanupPlanView>(`/api/machines/${machineId}/disk-cleanup/preview`).catch(() => null);
        if (fresh) {
          setPlan(unwrapPlan(fresh));
          setStale(true);
          return;
        }
      }
      setRunError(err);
    } finally {
      setRunning(false);
    }
  };

  const action = (
    <button ref={previewBtnRef} className="btn" type="button" disabled={loadingPreview} onClick={() => void openPreview()}>
      {loadingPreview ? w.cleanup.previewLoading : w.cleanup.previewAction}
    </button>
  );

  return (
    <>
      <Block wide title={w.cleanup.title} actions={action}>
        <p className="cb-note">{w.cleanup.hint}</p>
        {previewError !== null && <p className="alert" role="alert">{errorText(t, previewError)}</p>}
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
          busy={running}
          failure={runError}
          onRun={() => void runCleanup()}
          onClose={closeModal}
        />
      )}
    </>
  );
}

export function MachineDiskResources({ row, me, refresh }: { row: MachineRow; me: Me; refresh: () => Promise<void> }) {
  const t = useT();
  const { language } = useLanguage();
  const w = t.machines.diskResources;
  const [cleanupDone, setCleanupDone] = useState(false);
  const [announcement, setAnnouncement] = useState('');
  const disk = resolveMachineDisk(row, me);

  if (!disk) return null;
  if (!row.online) {
    return (
      <div className="cb-blocks cb-disk-section">
        <Block wide title={w.section}>
          <p role="status"><strong>{w.unavailable}</strong></p>
          <p className="cb-note">{w.unavailableHint}</p>
        </Block>
      </div>
    );
  }

  const rights = resolveRights(disk, row, me);
  const reasons = collectReasons(disk.admission);
  const areas = disk.fileAreas ?? [];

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
        reserveBytes={disk.hostReserveBytes}
        canMeasure={rights.canMeasure}
        refresh={refresh}
        onAnnounce={setAnnouncement}
      />
      <VmDiskBlock w={w} language={language} measure={disk.measures.dockerVm} />
      <QuotaBlock
        w={w}
        t={t}
        language={language}
        machineId={row.id}
        budget={disk.budget}
        reasons={reasons}
        canBudget={rights.canBudget}
        cleanupDone={cleanupDone}
        refresh={refresh}
        onAnnounce={setAnnouncement}
      />
      <UsageBlock w={w} language={language} me={me} budget={disk.budget} isReader={rights.isReader} />
      {!rights.isReader && areas.length > 0 && <FileAreasBlock w={w} language={language} areas={areas} />}
      {!rights.isReader && rights.canClean && (
        <CleanupBlock
          w={w}
          t={t}
          language={language}
          machineId={row.id}
          disk={disk}
          reasons={reasons}
          canBudget={rights.canBudget}
          refresh={refresh}
          onCleaned={() => setCleanupDone(true)}
        />
      )}
      {announcement && createPortal(<div className="sr" aria-live="polite" aria-atomic="true">{announcement}</div>, document.body)}
    </div>
  );
}
