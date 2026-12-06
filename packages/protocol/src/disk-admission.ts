import { z } from 'zod';

const Bytes = z.number().int().min(0);

/* The areas of a machine's disk a write is let in by (#2374): the computer's own disk, where Docker keeps its disk image
   on a Mac, and Docker's filesystem. */
export const DISK_SCOPES = ['host', 'dockerVm'] as const;
export const DiskScope = z.enum(DISK_SCOPES);
export type DiskScope = z.infer<typeof DiskScope>;
export const DISK_MEASURE_SOURCES = ['node', 'updater', 'hostMount'] as const;

/* How long a measure counts for admission after it was taken. */
export const DISK_MEASURE_VALID_MS = 15 * 60_000;

/* The budgets a machine's owner chooses from, in decimal bytes. */
export const DISK_BUDGETS = [10_000_000_000, 20_000_000_000] as const;

export const DiskMeasure = z.object({
  scope: DiskScope,
  source: z.enum(DISK_MEASURE_SOURCES),
  state: z.enum(['measured', 'unavailable', 'expired']),
  totalBytes: Bytes.nullable(),
  freeBytes: Bytes.nullable(),
  measuredAt: z.iso.datetime().nullable(),
  validUntil: z.iso.datetime().nullable(),
  why: z.string().max(300).nullable(),
});
export type DiskMeasure = z.infer<typeof DiskMeasure>;
type Source = DiskMeasure['source'];

export type DiskWeight = 'turn' | 'light' | 'heavy';
export type AdmitInput = {
  budget: { limitBytes: number; usedBytes: number; reservedBytes: number };
  host: DiskMeasure;
  dockerVm: DiskMeasure;
  hostReserveBytes: number;
  vmThresholdBytes: number;
  request: { bytes: number; weight: DiskWeight };
  held?: string[];
  now: Date;
};
export type AdmitReason = {
  code: 'budget_exhausted' | 'host_reserve' | 'vm_threshold' | 'measure_unavailable' | 'measure_expired';
  scope: 'budget' | DiskScope;
  effect: 'stop' | 'warn';
  actualBytes: number | null;
  thresholdBytes: number;
  resume: { usedAtMostBytes: number } | { freeAtLeastBytes: number } | { measured: true };
};
export type Admission = { status: 'allowed' | 'warning' | 'stopped'; reasons: AdmitReason[] };
export type DiskObject = { dev: number; ino: number; bytes: number; companyId: string | null; kind: string };
export type PhysicalUse = { usedBytes: number; sharedBytes: number; unattributedBytes: number; byCompany: { companyId: string; kind: string; bytes: number }[] };

const iso = (at: Date) => at.toISOString();

/* What a node, an updater or a read of the host's folder found of an area, counting for admission until validUntil. */
export function measured(scope: DiskScope, source: Source, disk: { total: number; free: number }, at: Date): DiskMeasure {
  return {
    scope, source, state: 'measured', totalBytes: disk.total, freeBytes: Math.min(disk.free, disk.total),
    measuredAt: iso(at), validUntil: iso(new Date(at.getTime() + DISK_MEASURE_VALID_MS)), why: null,
  };
}

/* An area nothing could measure, and why: no figures at all, which is not the same as none free. */
export function unavailable(scope: DiskScope, source: Source, why: string): DiskMeasure {
  return { scope, source, state: 'unavailable', totalBytes: null, freeBytes: null, measuredAt: null, validUntil: null, why };
}

/* The measure as it counts now: one past its time is outdated, its figures kept for the screen. */
export function currentMeasure(measure: DiskMeasure, now: Date): DiskMeasure {
  const outdated = measure.state === 'measured' && measure.validUntil !== null && now.getTime() > Date.parse(measure.validUntil);
  return outdated ? { ...measure, state: 'expired' } : measure;
}

/* What the host always keeps free, apart from the budget: a twentieth of its disk, never less than 15 GB. */
export const HOST_RESERVE_SHARE = 0.05;
export const HOST_RESERVE_MIN_BYTES = 15_000_000_000;
export const hostReserve = (totalBytes: number): number => Math.max(Math.round(totalBytes * HOST_RESERVE_SHARE), HOST_RESERVE_MIN_BYTES);

type StopCode = 'budget_exhausted' | 'host_reserve' | 'vm_threshold';
/* What each reason stops. Turns go on while Docker's disk is short and the budget is spent, as they did before the budget;
   checks wait while Docker's disk is short; only heavy work waits for the budget; nothing that writes goes past the host's
   reserve. */
const STOPS: Record<StopCode, Record<DiskWeight, boolean>> = {
  budget_exhausted: { turn: false, light: false, heavy: true },
  host_reserve: { turn: true, light: true, heavy: true },
  vm_threshold: { turn: false, light: true, heavy: true },
};
/* A reason that held a write lets it in again only with a tenth to spare, so admission does not go back and forth at the
   line. */
const SPARE = 0.1;

const effectOf = (code: StopCode, weight: DiskWeight): AdmitReason['effect'] => (STOPS[code][weight] ? 'stop' : 'warn');

function budgetReason({ budget, request, held }: AdmitInput): AdmitReason | null {
  const actual = budget.usedBytes + budget.reservedBytes + request.bytes;
  const resume = Math.round(budget.limitBytes * (1 - SPARE));
  const line = held?.includes('budget_exhausted') ? resume : budget.limitBytes;
  if (actual <= line) return null;
  return { code: 'budget_exhausted', scope: 'budget', effect: effectOf('budget_exhausted', request.weight), actualBytes: actual, thresholdBytes: budget.limitBytes, resume: { usedAtMostBytes: resume } };
}

/* The reason an area holds a write: too little free after it, or no figures that count, which only warns. */
function areaReason(input: AdmitInput, measure: DiskMeasure, threshold: number, code: 'host_reserve' | 'vm_threshold'): AdmitReason | null {
  const { request, held, now } = input;
  const scope = measure.scope;
  const current = currentMeasure(measure, now);
  if (current.state !== 'measured' || current.freeBytes === null) {
    const expired = current.state === 'expired';
    return { code: expired ? 'measure_expired' : 'measure_unavailable', scope, effect: 'warn', actualBytes: expired ? current.freeBytes : null, thresholdBytes: threshold, resume: { measured: true } };
  }
  const actual = Math.max(0, current.freeBytes - request.bytes);
  const resume = Math.round(threshold * (1 + SPARE));
  const line = held?.includes(code) ? resume : threshold;
  if (actual >= line) return null;
  return { code, scope, effect: effectOf(code, request.weight), actualBytes: actual, thresholdBytes: threshold, resume: { freeAtLeastBytes: resume } };
}

/* Whether a write of so many bytes may start now, and every reason that holds it or warns of it, each with its area, what
   was measured, its threshold and what lets it in again. held: the reasons that stopped it last, which let it in only with
   a tenth to spare. */
export function admitWrite(input: AdmitInput): Admission {
  const reasons = [
    budgetReason(input),
    areaReason(input, input.host, input.hostReserveBytes, 'host_reserve'),
    areaReason(input, input.dockerVm, input.vmThresholdBytes, 'vm_threshold'),
  ].filter((reason): reason is AdmitReason => reason !== null);
  const status = reasons.some(r => r.effect === 'stop') ? 'stopped' : reasons.length ? 'warning' : 'allowed';
  return { status, reasons };
}

/* What the objects on a disk take, each physical object once by its device and inode: in allocated bytes, those several
   companies or installations link to as shared and in none of them, those of no company apart, the rest by company and
   kind, the biggest first. */
export function physicalUse(objects: DiskObject[]): PhysicalUse {
  const found = new Map<string, { bytes: number; kind: string; owners: Set<string | null> }>();
  for (const o of objects) {
    const key = `${o.dev}:${o.ino}`;
    const entry = found.get(key) ?? { bytes: 0, kind: o.kind, owners: new Set<string | null>() };
    entry.bytes = Math.max(entry.bytes, o.bytes);
    entry.owners.add(o.companyId);
    found.set(key, entry);
  }
  const use: PhysicalUse = { usedBytes: 0, sharedBytes: 0, unattributedBytes: 0, byCompany: [] };
  const byCompany = new Map<string, { companyId: string; kind: string; bytes: number }>();
  for (const { bytes, kind, owners } of found.values()) {
    use.usedBytes += bytes;
    const [owner] = owners;
    if (owners.size > 1) use.sharedBytes += bytes;
    else if (owner === null || owner === undefined) use.unattributedBytes += bytes;
    else {
      const key = `${owner}\0${kind}`;
      const sum = byCompany.get(key) ?? { companyId: owner, kind, bytes: 0 };
      sum.bytes += bytes;
      byCompany.set(key, sum);
    }
  }
  use.byCompany = [...byCompany.values()].sort((a, b) => b.bytes - a.bytes || a.companyId.localeCompare(b.companyId) || a.kind.localeCompare(b.kind));
  return use;
}
