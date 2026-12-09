/* The kinds of what a machine keeps that a cleaning may take: a cache that can be made again, a temporary copy of work, a
   diagnostic log, an artifact of a build or a check, an old backup. A database is never taken, by any rule. Docker's build
   cache and its dangling images are none of these: the updater cleans them, and this cleaning never does. */
export type CleanupKind = 'cache' | 'temporaryCopy' | 'log' | 'artifact' | 'backup' | 'database';

/* Why an object must stay now, whatever its age: strongest first, as the plan names only the first one an object has. */
export const GUARDS = ['database', 'restore_point', 'only_copy', 'referenced', 'uncommitted', 'unpushed', 'active_job', 'in_use', 'other_area', 'other_disk', 'no_right', 'unreadable'] as const;
export type Guard = (typeof GUARDS)[number];
/* Why an object did not go: a guard, its term not yet over, all it takes held by links that stay, or, at the cleaning, that
   it changed since the plan or is gone already. */
export type SkipReason = Guard | 'not_due' | 'too_few_copies' | 'links_outside_scope' | 'changed' | 'gone';

/* A piece of a disk, an inode, by its device and number: the bytes its blocks take, how many links it has on the disk, and
   how many of them are in the object that names it. Its bytes come back only when the last link goes. */
export type Block = { id: string; bytes: number; links: number; here: number };

/* What the file store knows of an object that is a copy of one of its files: the file by its sha256, how many copies of
   it there are on every machine, this one among them, and whether anything refers to it. */
export type StoredCopy = { sha256: string; copies: number; referenced: boolean };

/* What a look at one object found: whose area it lies in and whose it is, its kind, when it last changed, the blocks it
   holds, each once, why it must stay, and a fingerprint that tells whether it changed since. series: which line of backups
   it is in, as the database's and the file store's rotate apart; stored: what the file store knows of it. */
export type CleanupObject = {
  id: string;
  area: string;
  kind: CleanupKind;
  owner: string;
  changedAt: number;
  blocks: Block[];
  guards: Guard[];
  fingerprint: string;
  series?: string;
  stored?: StoredCopy;
};

/* How long an object of a kind stays after its last change, and how many of the newest of each owner stay whatever their age. */
export type Retention = { maxAgeMs: number; keepNewest: number };
export type CleanupPolicy = Record<Exclude<CleanupKind, 'database'>, Retention>;

const DAY_MS = 24 * 3600_000;
/* How many copies of a file of the store stay on the machines, at the least, whatever a cleaning takes. */
export const STORE_MIN_COPIES = 2;
/* The terms a machine's owner starts with. A cache goes after a week unused, as the package store's entries do; a temporary
   copy after a day; a log after two weeks; an artifact after a week; and of the backups of an owner the three newest stay
   and the older ones go. A verified restore point, the only copy and a database never go, whatever these say. */
export const CLEANUP_POLICY: CleanupPolicy = {
  cache: { maxAgeMs: 7 * DAY_MS, keepNewest: 0 },
  temporaryCopy: { maxAgeMs: DAY_MS, keepNewest: 0 },
  log: { maxAgeMs: 14 * DAY_MS, keepNewest: 0 },
  artifact: { maxAgeMs: 7 * DAY_MS, keepNewest: 0 },
  backup: { maxAgeMs: 0, keepNewest: 3 },
};

/* An object the plan takes, and what of the bytes expected it brings: a block shared by several that go counts once, with
   the first of them. */
export type Planned = { id: string; area: string; kind: CleanupKind; owner: string; bytes: number; fingerprint: string };
/* path: where in an agent's folder the work on no remote is, a clone or '.' for the folder (#2489). */
export type Skip = { id: string; reason: SkipReason; bytes?: number; path?: string };
export type CleanupPlan = { at: string; expectedBytes: number; take: Planned[]; skips: Skip[] };

type Options = {
  now: number;
  /* The areas this cleaning may take from; what lies in any other stays. */
  areas: ReadonlySet<string>;
  policy?: CleanupPolicy;
  minCopies?: number;
};

const sum = (blocks: Block[]) => blocks.reduce((total, block) => total + block.bytes, 0);

/* What the looks say of each file of the store, by its sha256, where they differ as one taken a moment apart may: the
   fewest copies any of them counted, and referenced where any of them says so. */
export function filesOf(stored: Iterable<StoredCopy | undefined>): Map<string, StoredCopy> {
  const files = new Map<string, StoredCopy>();
  for (const one of stored) {
    if (!one) continue;
    const seen = files.get(one.sha256) ?? one;
    files.set(one.sha256, { sha256: one.sha256, copies: Math.min(seen.copies, one.copies), referenced: seen.referenced || one.referenced });
  }
  return files;
}

/* The strongest reason an object must stay, or null. */
function guardOf(object: CleanupObject, areas: ReadonlySet<string>, files: Map<string, StoredCopy>): Guard | null {
  const guards = new Set<Guard>(object.guards);
  if (object.kind === 'database') guards.add('database');
  if (object.stored && files.get(object.stored.sha256)?.referenced) guards.add('referenced');
  if (!areas.has(object.area)) guards.add('no_right');
  return GUARDS.find(guard => guards.has(guard)) ?? null;
}

/* The strongest reason each object must stay, by its id: of an object two looks named, the strongest either gave. */
function guardsById(objects: CleanupObject[], areas: ReadonlySet<string>, files: Map<string, StoredCopy>): Map<string, SkipReason> {
  const reasons = new Map<string, SkipReason>();
  for (const object of objects) {
    const guard = guardOf(object, areas, files), had = reasons.get(object.id) as Guard | undefined;
    if (guard && (!had || GUARDS.indexOf(guard) < GUARDS.indexOf(had))) reasons.set(object.id, guard);
  }
  return reasons;
}

/* Each object once, as the first look named it: one named twice would take two places among an owner's newest backups,
   or count its links of a shared block twice. */
function once(objects: CleanupObject[]): CleanupObject[] {
  const byId = new Map<string, CleanupObject>();
  for (const object of objects) if (!byId.has(object.id)) byId.set(object.id, object);
  return [...byId.values()];
}

/* The objects whose term is not over: younger than their kind's term, or among the newest of their owner's in that kind. */
function notDue(objects: CleanupObject[], now: number, policy: CleanupPolicy): Set<string> {
  const stay = new Set<string>();
  const groups = new Map<string, CleanupObject[]>();
  for (const object of objects) {
    const key = JSON.stringify([object.area, object.owner, object.kind, object.series ?? null]);
    groups.set(key, [...(groups.get(key) ?? []), object]);
  }
  for (const group of groups.values()) {
    const { maxAgeMs, keepNewest } = policy[group[0]!.kind as keyof CleanupPolicy];
    const newest = [...group].sort((a, b) => b.changedAt - a.changedAt);
    newest.forEach((object, index) => {
      if (index < keepNewest || now - object.changedAt < maxAgeMs) stay.add(object.id);
    });
  }
  return stay;
}

/* The copies of the store's files that would leave fewer than the floor on the machines; the first of a file go while
   enough stay. */
function belowFloor(due: CleanupObject[], minCopies: number, files: Map<string, StoredCopy>): Set<string> {
  const taken = new Map<string, number>(), stay = new Set<string>();
  for (const { id, stored } of due) {
    if (!stored) continue;
    const next = (taken.get(stored.sha256) ?? 0) + 1;
    if (files.get(stored.sha256)!.copies - next < minCopies) stay.add(id);
    else taken.set(stored.sha256, next);
  }
  return stay;
}

/* The blocks whose every link is in the objects that go, so that their bytes come back. */
function freedBlocks(going: CleanupObject[]): Set<string> {
  const links = new Map<string, { here: number; links: number }>();
  for (const block of going.flatMap(object => object.blocks)) {
    const seen = links.get(block.id);
    links.set(block.id, { here: (seen?.here ?? 0) + block.here, links: block.links });
  }
  return new Set([...links].filter(([, { here, links: all }]) => here >= all).map(([id]) => id));
}

/* What goes: the due objects without a guard, less those none of whose blocks would come back. Leaving one out may leave
   another's shared block with a link that stays, so it looks again until nothing more is left out. */
function going(due: CleanupObject[]): { take: CleanupObject[]; freed: Set<string>; idle: CleanupObject[] } {
  let take = due;
  const idle: CleanupObject[] = [];
  for (;;) {
    const freed = freedBlocks(take);
    const empty = take.filter(object => !object.blocks.some(block => freed.has(block.id)));
    if (!empty.length) return { take, freed, idle };
    idle.push(...empty);
    take = take.filter(object => !empty.includes(object));
  }
}

/* What each object that goes brings: the freed blocks it holds that no object before it brought. */
function shares(take: CleanupObject[], freed: Set<string>): Planned[] {
  const counted = new Set<string>();
  return take.map(object => {
    const mine = object.blocks.filter(block => freed.has(block.id) && !counted.has(block.id));
    for (const block of mine) counted.add(block.id);
    return { id: object.id, area: object.area, kind: object.kind, owner: object.owner, bytes: sum(mine), fingerprint: object.fingerprint };
  });
}

/* The plan of a cleaning from what a look found: what goes and the bytes that are expected to come back, counting a block
   shared by hard links once and only when every link of it goes, and what stays with its reason. It takes nothing itself. */
export function planCleanup(looked: CleanupObject[], { now, areas, policy = CLEANUP_POLICY, minCopies = STORE_MIN_COPIES }: Options): CleanupPlan {
  const files = filesOf(looked.map(object => object.stored));
  const reasons = guardsById(looked, areas, files);
  const objects = once(looked);
  const open = objects.filter(object => !reasons.has(object.id));
  const young = notDue(open, now, policy);
  for (const id of young) reasons.set(id, 'not_due');
  const due = open.filter(object => !young.has(object.id));
  const floor = belowFloor(due, minCopies, files);
  for (const id of floor) reasons.set(id, 'too_few_copies');
  const { take, freed, idle } = going(due.filter(object => !floor.has(object.id)));
  for (const object of idle) reasons.set(object.id, 'links_outside_scope');
  const planned = shares(take, freed);
  const skips = objects.filter(object => reasons.has(object.id)).map(object => ({ id: object.id, reason: reasons.get(object.id)!, bytes: sum(object.blocks) }));
  return { at: new Date(now).toISOString(), expectedBytes: planned.reduce((total, p) => total + p.bytes, 0), take: planned, skips };
}
