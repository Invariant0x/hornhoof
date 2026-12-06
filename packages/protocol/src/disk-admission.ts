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

export function measured(_scope: DiskScope, _source: Source, _disk: { total: number; free: number }, _at: Date): DiskMeasure {
  throw new Error('Not written yet.');
}

export function unavailable(_scope: DiskScope, _source: Source, _why: string): DiskMeasure {
  throw new Error('Not written yet.');
}

export function currentMeasure(_measure: DiskMeasure, _now: Date): DiskMeasure {
  throw new Error('Not written yet.');
}

export function hostReserve(_totalBytes: number): number {
  throw new Error('Not written yet.');
}

export function admitWrite(_input: AdmitInput): Admission {
  throw new Error('Not written yet.');
}

export function physicalUse(_objects: DiskObject[]): PhysicalUse {
  throw new Error('Not written yet.');
}
