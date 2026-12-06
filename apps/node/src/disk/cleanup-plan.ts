export type CleanupKind = 'cache' | 'temporaryCopy' | 'log' | 'artifact' | 'backup' | 'database';
export type Guard = 'database' | 'restore_point' | 'only_copy' | 'uncommitted' | 'unpushed' | 'active_job' | 'in_use' | 'other_area' | 'other_disk' | 'no_right' | 'unreadable';
export type SkipReason = Guard | 'not_due' | 'links_outside_scope' | 'changed' | 'gone';
export type Block = { id: string; bytes: number; links: number; here: number };
export type CleanupObject = { id: string; area: string; kind: CleanupKind; owner: string; changedAt: number; blocks: Block[]; guards: Guard[]; fingerprint: string };
export type Retention = { maxAgeMs: number; keepNewest: number };
export type CleanupPolicy = Record<Exclude<CleanupKind, 'database'>, Retention>;
export const CLEANUP_POLICY: CleanupPolicy = {
  cache: { maxAgeMs: 0, keepNewest: 0 },
  temporaryCopy: { maxAgeMs: 0, keepNewest: 0 },
  log: { maxAgeMs: 0, keepNewest: 0 },
  artifact: { maxAgeMs: 0, keepNewest: 0 },
  backup: { maxAgeMs: 0, keepNewest: 0 },
};
export type Planned = { id: string; area: string; kind: CleanupKind; owner: string; bytes: number; fingerprint: string };
export type Skip = { id: string; reason: SkipReason; bytes?: number };
export type CleanupPlan = { at: string; expectedBytes: number; take: Planned[]; skips: Skip[] };
type Options = { now: number; areas: ReadonlySet<string>; policy?: CleanupPolicy };

export function planCleanup(_objects: CleanupObject[], _options: Options): CleanupPlan {
  return { at: '', expectedBytes: -1, take: [], skips: [] };
}
