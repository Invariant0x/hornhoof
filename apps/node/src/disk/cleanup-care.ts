import { lstat, readdir, readFile, rename, writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { CLEANUP_POLICY, planCleanup, type CleanupKind, type CleanupObject, type CleanupPlan, type Skip } from './cleanup-plan.js';
import { CLEANUP_FOLDER, finishCleanup, lookAt, measureDisk, runCleanup, type CleanupArea, type CleanupEntry, type CleanupLive, type CleanupResult, type DiskMeasure } from './cleanup-run.js';
import { removeLowly } from './low-priority.js';

/* The parts of a node's own folder a cleaning takes from (#2393), with the kind of what lies in each and how its objects are
   named: a cache of dependencies or of a test environment by its key, 7 days unused; a mirror of a repository the node's
   calls clone from, and a folder a test run of an older node left, a day; a recording of a terminal, two weeks. The folders
   the agents write in are #2415's. */
type AreaKind = { name: string; at: string[]; kind: Exclude<CleanupKind, 'database' | 'backup'>; objects: (root: string) => Promise<string[]>; marks: string[]; firstSeen?: true };

const KEYED = /^[a-f0-9]{64}$/;
const names = async (root: string): Promise<string[]> => (await readdir(root).catch(() => [] as string[])).filter(name => name !== CLEANUP_FOLDER);
const keyed = (folders: string[]) => async (root: string): Promise<string[]> =>
  (await Promise.all(folders.map(async folder => (await names(join(root, folder))).filter(name => KEYED.test(name)).map(name => `${folder}/${name}`)))).flat();
const isLink = (target: string): Promise<boolean> => lstat(target).then(st => st.isSymbolicLink(), () => false);
const why = (err: unknown): string => (err instanceof Error ? err.message : String(err));
const sayUnkept = (log: Options['log'], err: unknown): void =>
  log?.(`When the disk's cleaning first saw each object could not be kept: ${why(err)}`);

async function plainAreaRoot(base: string, segments: string[]): Promise<boolean> {
  let at = base;
  for (const segment of segments) {
    at = join(at, segment);
    const st = await lstat(at).catch(() => null);
    if (!st?.isDirectory()) return false;
  }
  return true;
}

async function linkedInArea(areaRoot: string, path: string): Promise<boolean> {
  const sub = dirname(path);
  if (sub !== '.' && (await isLink(join(areaRoot, sub)))) return true;
  return isLink(join(areaRoot, path));
}

export const NODE_AREAS: readonly AreaKind[] = [
  /* A cache says when it was last used in USED, or else when it was made in READY.json: its files keep the time they were
     stored with, 2001. One with neither counts from when a pass first saw it. */
  { name: 'cache', at: ['cache'], kind: 'cache', objects: keyed(['dependencies', 'environments']), marks: ['USED', 'READY.json'], firstSeen: true },
  /* A mirror says when a call last took a clone from it in hh-used. */
  { name: 'mirrors', at: ['work', '.git-mirrors'], kind: 'temporaryCopy', objects: names, marks: ['hh-used'] },
  { name: 'tests', at: ['tests'], kind: 'temporaryCopy', objects: names, marks: [] },
  { name: 'recordings', at: ['.hh-recordings'], kind: 'log', objects: names, marks: [] },
];

/* When a pass first saw each cache that says nothing of its use, kept in the node's own folder, beside the caches: its term
   counts from then, never from the time of 2001 its files keep, so the first pass that finds it never takes it. */
export const SEEN_FILE = 'disk-cleanup-seen.json';

type Options = {
  dir: string;
  /* What runs on the machine now, beyond what the node itself knows. */
  live?: CleanupLive;
  /* Whether an area is in use now, and none of it may go: a mirror while a call clones, a test folder while a check runs. */
  busy?: (area: string) => boolean;
  now?: () => number;
  log?: (line: string) => void;
  /* How an object that went aside is taken away: by rm, last in line for the disk, unless a test says otherwise. */
  remove?: (path: string) => Promise<void>;
};

/* A plan with the objects it named, as the cleaning that carries it out takes them. */
export type NodePlan = { plan: CleanupPlan; entries: CleanupEntry[] };

/* What the node may be told to clean, by the word that asks for it: the areas named, while none of them is busy. */
export type MayClean = (area: string) => boolean;

export class NodeCleanup {
  private last: NodePlan | null = null;
  private result: CleanupResult | null = null;

  constructor(private readonly options: Options) {}

  /* The areas, each where it is in the node's folder. */
  areas(): CleanupArea[] {
    return NODE_AREAS.map(area => ({ name: area.name, root: join(this.options.dir, ...area.at) }));
  }

  /* The last plan made, which a cleaning at the owner's word carries out, and the last cleaning's result. */
  get planned(): NodePlan | null {
    return this.last;
  }

  get done(): CleanupResult | null {
    return this.result;
  }

  /* A plan of what may go now, for the owner to look at first: the one a cleaning at the owner's word carries out. */
  async plan(): Promise<NodePlan> {
    this.last = await this.makePlan();
    return this.last;
  }

  /* An object whose marks say its term is not over stays as not due without a walk of it, so a plan reads no more of the
     disk than what may go. */
  private async makePlan(): Promise<NodePlan> {
    const now = this.now();
    const entries = await this.entries(now);
    const due: CleanupEntry[] = [], early: Skip[] = [];
    for (const entry of entries) {
      if (await this.notDueYet(entry, now)) early.push({ id: `${entry.area}/${entry.path}`, reason: 'not_due' });
      else due.push(entry);
    }
    const looked: CleanupObject[] = await lookAt(this.areas(), due, this.live());
    const plan = planCleanup(looked, { now, areas: new Set(NODE_AREAS.map(area => area.name)) });
    return { plan: { ...plan, skips: [...plan.skips, ...early] }, entries: due };
  }

  /* Carries out a plan, each object looked at again first, while its area may be cleaned: the word that asks for it names
     the area, and nothing of the node uses it now. It runs last in line for the disk. */
  async clean({ plan, entries }: NodePlan, mayClean: MayClean = () => true, signal?: AbortSignal): Promise<CleanupResult> {
    const busy = this.options.busy ?? (() => false);
    this.result = await runCleanup(plan, {
      areas: this.areas(),
      entries,
      live: this.live(),
      scope: 'dockerVm',
      measure: () => this.measure(),
      mayClean: area => mayClean(area) && !busy(area),
      remove: this.remove,
      ...(signal ? { signal } : {}),
    });
    return this.result;
  }

  /* The disk the node's folders are on, as a cleaning measures it before and after. */
  measure(): Promise<DiskMeasure> {
    return measureDisk('dockerVm', this.options.dir, this.now());
  }

  /* The care pass's cleaning: what is due goes. The plan the owner looks at stays as it was. */
  async pass(): Promise<CleanupResult> {
    const result = await this.clean(await this.makePlan());
    if (result.released.length) this.options.log?.(`The disk's cleaning took ${result.actualBytes} bytes back from ${result.released.length} objects whose term was over.`);
    return result;
  }

  /* Finishes what a cleaning cut off by a stop of the node left aside: run again, it finds nothing more to do. */
  async finish(): Promise<{ actualBytes: number }> {
    const finished = await finishCleanup(this.areas(), this.live(), this.remove);
    if (finished.released.length) this.options.log?.(`A cleaning the node's stop cut off is finished: ${finished.actualBytes} bytes came back.`);
    return finished;
  }

  private get remove(): (path: string) => Promise<void> {
    return this.options.remove ?? (path => removeLowly(path));
  }

  private now(): number {
    return (this.options.now ?? Date.now)();
  }

  /* A mirror holds what its remote holds, and a test folder a commit of it: neither keeps work of its own. */
  private live(): CleanupLive {
    return { unpublished: async () => null, ...this.options.live };
  }

  /* Every object in the areas; a cache that says nothing of its use with when a pass first saw it, which is kept for the next. */
  private async entries(now: number): Promise<CleanupEntry[]> {
    const seen = await this.readSeen(), kept = new Map<string, number>();
    const entries: CleanupEntry[] = [];
    for (const area of NODE_AREAS) {
      if (!(await plainAreaRoot(this.options.dir, area.at))) continue;
      const root = join(this.options.dir, ...area.at);
      for (const path of await area.objects(root)) {
        const entry: CleanupEntry = { area: area.name, path, kind: area.kind, owner: 'node' };
        const id = `${area.name}/${path}`;
        const linked = await linkedInArea(root, path);
        if (!linked && area.firstSeen && !(await this.marks(area, path)).some(Boolean)) kept.set(id, seen.get(id) ?? now);
        entries.push(kept.has(id) ? { ...entry, seenSince: kept.get(id)! } : entry);
      }
    }
    await this.writeSeen(kept);
    return entries;
  }

  /* When an object's marks of use last changed, 0 for one that is not there. */
  private marks(area: AreaKind, path: string): Promise<number[]> {
    const object = join(this.options.dir, ...area.at, path);
    return Promise.all(area.marks.map(mark => lstat(join(object, mark)).then(st => st.mtimeMs, () => 0)));
  }

  /* Whether an object's marks say its term is not over: its marks of use, or for a cache with neither when a pass first saw
     it. A mark only ever keeps an object; whether one may go, a walk of all of it says, by the times of its files. */
  private async notDueYet(entry: CleanupEntry, now: number): Promise<boolean> {
    const area = NODE_AREAS.find(one => one.name === entry.area)!;
    if (await linkedInArea(join(this.options.dir, ...area.at), entry.path)) return false;
    return now - Math.max(entry.seenSince ?? 0, ...(await this.marks(area, entry.path))) < CLEANUP_POLICY[area.kind].maxAgeMs;
  }

  private async readSeen(): Promise<Map<string, number>> {
    try {
      const parsed: unknown = JSON.parse(await readFile(join(this.options.dir, SEEN_FILE), 'utf8'));
      if (!parsed || typeof parsed !== 'object') return new Map();
      return new Map(Object.entries(parsed).filter((pair): pair is [string, number] => typeof pair[1] === 'number' && Number.isFinite(pair[1])));
    } catch {
      return new Map();
    }
  }

  private async writeSeen(seen: Map<string, number>): Promise<void> {
    const file = join(this.options.dir, SEEN_FILE);
    try {
      await writeFile(`${file}.next`, JSON.stringify(Object.fromEntries(seen)), { mode: 0o600 });
      await rename(`${file}.next`, file);
    } catch (err) {
      sayUnkept(this.options.log, err);
    }
  }
}
