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

/* The budgets a machine's owner picks at a click, in decimal bytes: any whole number of GB from the first up to what the
   disk allows may be chosen as well, and the second is the one a company has until it chooses. */
export const DISK_BUDGETS = [10_000_000_000, 20_000_000_000] as const;
export const DISK_BUDGET_MIN_BYTES = DISK_BUDGETS[0];
export const DISK_BUDGET_DEFAULT_BYTES = DISK_BUDGETS[1];
/* A budget is whole bytes, at least 10 GB. What the disk allows at most is the node's to judge, which knows the disk
   (budgetCeiling); here and on the server only a figure no number can hold is refused. */
export const DiskBudgetBytes = z.number().int().min(DISK_BUDGET_MIN_BYTES).max(Number.MAX_SAFE_INTEGER);
/* What a heavy check keeps of a budget from before it queues until it ends: checks, builds and dependencies that write more
   than they say before they start, so one size for all (#2374). */
export const CHECK_DISK_RESERVE_BYTES = 2_000_000_000;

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
  /* Why an area could not be measured, and when an outdated measure was taken. */
  why?: string | null;
  measuredAt?: string | null;
};
export type Admission = { status: 'allowed' | 'warning' | 'stopped'; reasons: AdmitReason[] };

const ADMIT_CODES = ['budget_exhausted', 'host_reserve', 'vm_threshold', 'measure_unavailable', 'measure_expired'] as const;
const AdmitReasonSchema = z.object({
  code: z.enum(ADMIT_CODES),
  scope: z.enum(['budget', 'host', 'dockerVm']),
  effect: z.enum(['stop', 'warn']),
  actualBytes: Bytes.nullable(),
  thresholdBytes: Bytes,
  resume: z.union([z.object({ usedAtMostBytes: Bytes }), z.object({ freeAtLeastBytes: Bytes }), z.object({ measured: z.literal(true) })]),
  why: z.string().max(300).nullable().optional(),
  measuredAt: z.iso.datetime().nullable().optional(),
});
const AdmissionSchema = z.object({ status: z.enum(['allowed', 'warning', 'stopped']), reasons: z.array(AdmitReasonSchema).max(ADMIT_CODES.length) });
/* What a node says of its machine's disk as a whole: the budget of its company, the host's reserve, both areas as measured,
   and what a turn, a short check and heavy work may start now. */
export const MachineDisk = z.object({
  /* The budget of the company the node serves and what that company takes of it: the book counts each company on a machine
     apart, while the computer's own reserve is one for all. */
  budget: z.object({ limitBytes: DiskBudgetBytes, usedBytes: Bytes, reservedBytes: Bytes }),
  hostReserveBytes: Bytes,
  /* Since when new turns wait for the disk, while they do; null while they may start. */
  heldSince: z.iso.datetime().nullable(),
  measures: z.object({ host: DiskMeasure.refine(m => m.scope === 'host'), dockerVm: DiskMeasure.refine(m => m.scope === 'dockerVm') }),
  admission: z.object({ turn: AdmissionSchema, light: AdmissionSchema, heavy: AdmissionSchema }),
});
export type MachineDisk = z.infer<typeof MachineDisk>;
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

/* The most a budget may be: the disk's size less the computer's reserve, never less than the 20 GB a company has by default,
   so the choices of 10 and 20 GB stay on a small disk, and with the disk's size unknown nothing above that is let in. */
export const budgetCeiling = (totalBytes: number | null, reserveBytes: number): number =>
  Math.max(DISK_BUDGET_DEFAULT_BYTES, totalBytes === null ? 0 : totalBytes - reserveBytes);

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

/* The budget as it counts now: never more than the disk allows as last measured, its size less the computer's reserve, and
   while no measure of the disk counts, never more than the 20 GB a company has by default (Security #2488). A budget chosen
   while the disk was measured, or before the reserve grew, stops at that line, for the reserve only warns without a measure. */
function budgetNow({ budget, host, hostReserveBytes, now }: AdmitInput): number {
  const current = currentMeasure(host, now);
  return Math.min(budget.limitBytes, budgetCeiling(current.state === 'measured' ? current.totalBytes : null, hostReserveBytes));
}

function budgetReason(input: AdmitInput): AdmitReason | null {
  const { budget, request, held } = input;
  const limit = budgetNow(input);
  const actual = budget.usedBytes + budget.reservedBytes + request.bytes;
  const resume = Math.round(limit * (1 - SPARE));
  const line = held?.includes('budget_exhausted') ? resume : limit;
  if (actual <= line) return null;
  return { code: 'budget_exhausted', scope: 'budget', effect: effectOf('budget_exhausted', request.weight), actualBytes: actual, thresholdBytes: limit, resume: { usedAtMostBytes: resume } };
}

/* The reason an area holds a write: too little free after it, or no figures that count, which only warns. */
function areaReason(input: AdmitInput, measure: DiskMeasure, threshold: number, code: 'host_reserve' | 'vm_threshold'): AdmitReason | null {
  const { request, held, now } = input;
  const scope = measure.scope;
  const current = currentMeasure(measure, now);
  if (current.state !== 'measured' || current.freeBytes === null) {
    const expired = current.state === 'expired';
    const base = { scope, effect: 'warn' as const, thresholdBytes: threshold, resume: { measured: true as const } };
    return expired ? { code: 'measure_expired', ...base, actualBytes: current.freeBytes, measuredAt: current.measuredAt } : { code: 'measure_unavailable', ...base, actualBytes: null, why: current.why };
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
  const use: PhysicalUse = { usedBytes: 0, sharedBytes: 0, unattributedBytes: 0, byCompany: [] };
  const byCompany = new Map<string, CompanyPart>();
  for (const object of byInode(objects).values()) countObject(use, byCompany, object);
  use.byCompany = [...byCompany.values()].sort(biggestFirst);
  return use;
}

type Found = { bytes: number; kind: string; owners: Set<string | null> };
type CompanyPart = PhysicalUse['byCompany'][number];

/* Each physical object once, by its device and inode: the most bytes any link to it says, and every company that links. */
function byInode(objects: DiskObject[]): Map<string, Found> {
  const found = new Map<string, Found>();
  for (const o of objects) {
    const key = `${o.dev}:${o.ino}`;
    const entry = found.get(key) ?? { bytes: 0, kind: o.kind, owners: new Set<string | null>() };
    entry.bytes = Math.max(entry.bytes, o.bytes);
    entry.owners.add(o.companyId);
    found.set(key, entry);
  }
  return found;
}

/* One object in the use: shared when several link to it, apart when no company does, else its company's of its kind. */
function countObject(use: PhysicalUse, byCompany: Map<string, CompanyPart>, { bytes, kind, owners }: Found): void {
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

const biggestFirst = (a: CompanyPart, b: CompanyPart): number => b.bytes - a.bytes || a.companyId.localeCompare(b.companyId) || a.kind.localeCompare(b.kind);

const DECIMAL_GB = 1_000_000_000;

/* The least budget, in whole GB, at which heavy work starts again for a company that takes so much now: a spent budget lets
   work in only once a tenth is below its limit, and the first check needs its own room. */
export const budgetToResume = (usedBytes: number, reservedBytes: number): number =>
  Math.ceil((usedBytes + reservedBytes + CHECK_DISK_RESERVE_BYTES) / (1 - SPARE) / DECIMAL_GB) * DECIMAL_GB;

/* Bytes in decimal GB to a tenth: what is free or used rounded down, what is needed rounded up, never overstating room. */
const gbDown = (bytes: number) => `${Math.floor((bytes / DECIMAL_GB) * 10) / 10} GB`;
const gbUp = (bytes: number) => `${Math.ceil((bytes / DECIMAL_GB) * 10) / 10} GB`;
const AREA: Record<DiskScope, string> = { host: "the computer's own disk", dockerVm: "Docker's disk" };
const opening = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);
const sentence = (text: string) => (/[.!?]$/.test(text) ? text : `${text}.`);
const resumeBytes = (reason: AdmitReason) => ('usedAtMostBytes' in reason.resume ? reason.resume.usedAtMostBytes : 'freeAtLeastBytes' in reason.resume ? reason.resume.freeAtLeastBytes : 0);

/* What a machine's owner and Operations read of a reason, in English: what is short, the figure and the threshold with
   their units, and what lets the work start again. The screens say the same in each language from the reason's fields. */
export function admissionWords(reason: AdmitReason): string {
  return WORDS[reason.code](reason, reason.actualBytes ?? 0, resumeBytes(reason));
}

/* The words of each reason, from its figure and what lets the work in again. */
type Words = (reason: AdmitReason, actual: number, resume: number) => string;

function budgetWords(reason: AdmitReason, actual: number, resume: number): string {
  return `Hornhoof's disk budget on this machine is spent: ${gbDown(actual)} used or let in, of a budget of ${gbDown(reason.thresholdBytes)}. Builds, full checks and new working copies wait until at most ${gbDown(resume)} is used: clean up, or choose a bigger budget on the machine's card, up to the size of its disk less the computer's reserve.`;
}

const reserveWords: Words = (reason, actual, resume) =>
  `The computer's own disk is short: ${gbDown(actual)} free after this write, and Hornhoof keeps ${gbUp(reason.thresholdBytes)} free there. No new turn, check or build starts until ${gbUp(resume)} is free on the computer; what runs goes on.`;

const vmWords: Words = (reason, actual, resume) =>
  `Docker's disk is short: ${gbDown(actual)} free after this write, and checks and builds need ${gbUp(reason.thresholdBytes)} free there. They wait until ${gbUp(resume)} is free; turns go on.`;

function unmeasuredWords(reason: AdmitReason): string {
  const kept = reason.scope === 'host' ? `its reserve of ${gbUp(reason.thresholdBytes)}` : `the ${gbUp(reason.thresholdBytes)} checks need`;
  return `${opening(AREA[reason.scope as DiskScope])} could not be measured: ${sentence(reason.why ?? 'no measure came')} Work goes on, but Hornhoof cannot keep ${kept} there until it can measure it.`;
}

const expiredWords: Words = (reason, actual) =>
  `The last measure of ${AREA[reason.scope as DiskScope]} is too old to count: ${gbDown(actual)} free at ${reason.measuredAt ?? 'an unknown time'}. Work goes on until a new measure comes.`;

const WORDS: Record<AdmitReason['code'], Words> = {
  budget_exhausted: budgetWords,
  host_reserve: reserveWords,
  vm_threshold: vmWords,
  measure_unavailable: unmeasuredWords,
  measure_expired: expiredWords,
};
