import type { CleanupKind, CleanupObject, CleanupPlan, Guard, Skip } from './cleanup-plan.js';
import type { CloneRun, Holder } from '../task-copies.js';

export const CLEANUP_FOLDER = '.hh-cleanup';
export type CleanupArea = { name: string; root: string };
export type CleanupEntry = { area: string; path: string; kind: CleanupKind; owner: string; restorePoint?: boolean; onlyCopy?: boolean };
export type CleanupLive = {
  holders?: () => Promise<Holder[] | null>;
  activeJobs?: () => Iterable<string>;
  unpublished?: (path: string) => Promise<Guard | null>;
  uids?: readonly number[];
};
export type DiskMeasure = {
  scope: 'host' | 'dockerVm';
  source: 'node' | 'updater' | 'hostMount';
  state: 'measured' | 'unavailable' | 'expired';
  totalBytes: number | null;
  freeBytes: number | null;
  measuredAt: string | null;
  validUntil: string | null;
  why: string | null;
};
export type Released = { id: string; bytes: number };
export type CleanupResult = {
  state: 'complete' | 'partial' | 'interrupted';
  scope: DiskMeasure['scope'];
  expectedBytes: number;
  actualBytes: number | null;
  measurement: 'measured' | 'unavailable';
  released: Released[];
  skips: Skip[];
  before: DiskMeasure | null;
  after: DiskMeasure | null;
};
type RunOptions = {
  areas: CleanupArea[];
  entries: CleanupEntry[];
  live: CleanupLive;
  scope: DiskMeasure['scope'];
  mayClean?: (area: string) => boolean | Promise<boolean>;
  signal?: AbortSignal;
  measure?: () => Promise<DiskMeasure>;
  remove?: (path: string) => Promise<void>;
};

export async function lookAt(_areas: CleanupArea[], _entries: CleanupEntry[], _live: CleanupLive): Promise<CleanupObject[]> {
  return [];
}
export async function runCleanup(plan: CleanupPlan, options: RunOptions): Promise<CleanupResult> {
  return { state: 'complete', scope: options.scope, expectedBytes: plan.expectedBytes, actualBytes: null, measurement: 'unavailable', released: [], skips: [], before: null, after: null };
}
export async function finishCleanup(_areas: CleanupArea[], _live: CleanupLive): Promise<{ released: Released[]; actualBytes: number | null }> {
  return { released: [], actualBytes: null };
}
export async function occupiedBytes(_paths: string[]): Promise<number> {
  return -1;
}
export function gitGuard(_run: CloneRun): (path: string) => Promise<Guard | null> {
  return async () => null;
}
