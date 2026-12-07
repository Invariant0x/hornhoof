import { DISK_CLEANED_MAX, DISK_COPIES_MAX, DISK_IGNORED_MAX, DISK_KEPT_MAX, DiskReport } from '@hornhoof/protocol';
import type { Cleaner, ListedCopy, Stay } from './clean.js';
import type { DockerDisk } from './docker.js';
import { DiskCleaned, DiskLow, diskResume, diskThreshold, lightThreshold, type DiskSettings, type Removal } from './state.js';

export type Disk = { total: number; free: number };

/* The room a light check needs, as the last pass found it: what is free, what such a check needs, and since when the node
   has been short of it. */
export type LightRoom = { free: number; threshold: number; low: DiskReport['low'] };

type Options = {
  /* The total and free space of the disk the node's folders are on; null where it cannot be read. */
  disk: () => Disk | null | Promise<Disk | null>;
  settings: DiskSettings;
  cleaners: Cleaner[];
  /* Docker figures handed to the node by the machine's updater; null when absent or stale. */
  docker?: () => DockerDisk | null | Promise<DockerDisk | null>;
  now?: () => Date;
  log?: (line: string) => void;
};

const why = (err: unknown) => (err instanceof Error ? err.message : String(err));

/* The longest agent id and path the report carries. */
const AGENT_MAX = 64;
const PATH_MAX = 300;

/* What stays, as the report can carry it: a path too long keeps its end, where a person finds the copy, and an entry under a
   folder that is no agent id of Hornhoof's goes. */
const fit = (path: string) => (path.length > PATH_MAX ? `…${path.slice(-(PATH_MAX - 1))}` : path);
function fitted(stay: Stay): Stay | null {
  if (stay.agent.length > AGENT_MAX) return null;
  return { ...stay, path: fit(stay.path), ...(stay.ignored ? { ignored: stay.ignored.slice(0, DISK_IGNORED_MAX).map(fit) } : {}) };
}
function fittedCopy(copy: ListedCopy): ListedCopy | null {
  if (copy.agent.length > AGENT_MAX) return null;
  return { ...copy, path: fit(copy.path) };
}

/* A node's care of its disk. Each pass first removes what of Hornhoof's share can come back, part by part, then measures the
   disk and each part, and finds whether the node is low: still under its threshold after the cleaning, so it takes no new
   heavy work, or under what a light check needs, so it takes no check at all. A part whose cleaning or measuring fails frees
   nothing and is left out; the others go on. A quick pass runs only what each part can clean in a moment, and reads the disk
   again, keeping what the last full pass measured. */
export class DiskKeeper {
  private readonly lowState = new DiskLow();
  private readonly lightState = new DiskLow();
  private readonly removed = new DiskCleaned();
  private last: DiskReport | null = null;
  private lastLight: LightRoom | null = null;
  private dockerCleaned: DiskReport['cleaned'] = [];

  constructor(private readonly options: Options) {}

  async pass(quick = false): Promise<DiskReport | null> {
    const { cleaners, now = () => new Date(), log = () => {} } = this.options;
    const brief = quick && this.last !== null;
    const removals: Removal[] = [];
    for (const cleaner of cleaners) {
      try {
        const bytes = brief ? await (cleaner.quick?.() ?? 0) : await cleaner.clean();
        if (bytes > 0) {
          removals.push({ part: cleaner.part, bytes });
          log(`Removed ${bytes} bytes of ${cleaner.part} that can come back.`);
        }
      } catch (err) {
        log(`Could not clean ${cleaner.part}: ${why(err)}`);
      }
    }
    const at = now();
    this.removed.add(removals, at);
    return this.measureAt(at, brief);
  }

  /* The node's parts and its disk measured again, nothing cleaned: no rm, no dedupe, du alone, last in line for the disk.
     What a finished write of the node holds in the machine's book is measured so, out of the node's turn (#2393, F2). */
  measure(): Promise<DiskReport | null> {
    return this.measureAt(this.nowAt());
  }

  /* The disk and each part measured, or after a quick pass the parts as the last full pass measured them (#2083). */
  private async measureAt(at: Date, brief = false): Promise<DiskReport | null> {
    const { cleaners, settings, log = () => {} } = this.options;
    const disk = await this.options.disk();
    if (!disk) { this.lastLight = null; return (this.last = null); }
    const parts = brief ? { ...this.last!.parts } : await this.measured(cleaners, log);
    const free = Math.min(disk.free, disk.total), threshold = diskThreshold(disk.total, settings);
    const low = this.lowState.after([{ free, threshold }], at);
    this.lightAt(free, disk.total, at);
    const cleaned = cleanedOf(this.removed, at, this.dockerCleaned);
    const kept = keptOf(cleaners), copies = copiesOf(cleaners);
    const report: DiskReport = { total: disk.total, free, threshold, parts, low, cleaned, kept, ...(copies.length ? { copies } : {}) };
    this.last = carried(report, log);
    return this.last;
  }

  /* The disk and Docker's figures read again without a walk, while another node of the machine walks its folders (#2393):
     what each of this node's parts takes stays as its last pass found, and whether it is short counts from the disk now
     without tripping low-space hysteresis before a cleaning has run. None before a first pass, or while short. The room of
     a light check follows the disk now too (#2083). */
  async glance(): Promise<DiskReport | null> {
    const last = this.last;
    if (!last) return null;
    const disk = await this.options.disk();
    if (!disk) { this.lastLight = null; return (this.last = null); }
    const free = Math.min(disk.free, disk.total), threshold = diskThreshold(disk.total, this.options.settings);
    if (needsFullPass(free, threshold, Boolean(last.low))) return null;
    const at = this.nowAt();
    const docker = await this.dockerNow();
    this.dockerCleaned = docker?.cleaned ?? [];
    const low = this.lowState.after([{ free, threshold }], at);
    this.lightAt(free, disk.total, at);
    const cleaned = cleanedOf(this.removed, at, this.dockerCleaned);
    const parts = glancedParts(this.options.cleaners, last.parts, docker);
    this.last = { ...last, total: disk.total, free, threshold, low, cleaned, parts };
    return this.last;
  }

  /* What each part takes, and what Docker holds, as a full pass or a measure reads them; Docker's cleaning stays named until
     the next read of its figures, which a quick pass does not make. */
  private async measured(cleaners: Cleaner[], log: (line: string) => void): Promise<DiskReport['parts']> {
    const docker = await this.dockerNow();
    this.dockerCleaned = docker?.cleaned ?? [];
    return partsOf(cleaners, docker, log);
  }

  /* The room a light check needs, from the disk as it was just read (#2083). */
  private lightAt(free: number, total: number, at: Date): void {
    const threshold = lightThreshold(total, this.options.settings);
    this.lastLight = { free, threshold, low: this.lightState.after([{ free, threshold }], at) };
  }

  private nowAt(): Date {
    return (this.options.now ?? (() => new Date()))();
  }

  private async dockerNow(): Promise<DockerDisk | null> {
    if (!this.options.docker) return null;
    return Promise.resolve()
      .then(() => this.options.docker!())
      .catch((err: unknown) => {
        this.options.log?.(`Could not read Docker disk figures: ${why(err)}`);
        return null;
      });
  }

  /* What the last pass found, for the node's load report. */
  get report(): DiskReport | null {
    return this.last;
  }

  /* The room a light check needs, as the last pass found it; null where the disk could not be read. */
  get light(): LightRoom | null {
    return this.lastLight;
  }

  /* Whether the node takes no new checks or builds now. */
  get low(): boolean {
    return Boolean(this.last?.low);
  }
}

/* What went lately, the node's own cleaning and Docker's as the updater last read it, the latest first. */
function cleanedOf(removed: DiskCleaned, at: Date, docker: DiskReport['cleaned']): DiskReport['cleaned'] {
  return [...removed.list(at), ...docker]
    .sort((a, b) => Date.parse(b.at) - Date.parse(a.at))
    .slice(0, DISK_CLEANED_MAX);
}

/* Whether a glance leaves the disk to a full pass: under its threshold, or still under the resume level while it is low. */
const needsFullPass = (free: number, threshold: number, wasLow: boolean): boolean =>
  free < (wasLow ? diskResume(threshold) : threshold);

/* What each of the node's own parts takes as its last pass found it, and Docker's parts as the updater read them now. */
function glancedParts(cleaners: Cleaner[], previous: DiskReport['parts'], docker: DockerDisk | null): DiskReport['parts'] {
  const own = Object.fromEntries(cleaners.flatMap(c => (previous[c.part] === undefined ? [] : [[c.part, previous[c.part]]])));
  return { ...own, ...(docker?.parts ?? {}) };
}

/* What each part takes now, with Docker's parts as the updater read them; a part that cannot be measured is left out. */
async function partsOf(cleaners: Cleaner[], docker: DockerDisk | null, log: (line: string) => void): Promise<DiskReport['parts']> {
  const parts: DiskReport['parts'] = { ...(docker?.parts ?? {}) };
  for (const cleaner of cleaners) {
    try {
      parts[cleaner.part] = await cleaner.size();
    } catch (err) {
      log(`Could not measure ${cleaner.part}: ${why(err)}`);
    }
  }
  return parts;
}

/* What stays and why, the biggest first, as much as the report carries. */
function keptOf(cleaners: Cleaner[]): NonNullable<DiskReport['kept']> {
  return cleaners
    .flatMap(c => (c.kept?.() ?? []).flatMap(stay => {
      const fit = fitted(stay);
      return fit ? [{ part: c.part, ...fit }] : [];
    }))
    .sort((a, b) => b.bytes - a.bytes)
    .slice(0, DISK_KEPT_MAX);
}

/* The copies only this node holds, the biggest first, as many as the report carries. */
function copiesOf(cleaners: Cleaner[]): ListedCopy[] {
  return cleaners
    .flatMap(c => (c.copies?.() ?? []).flatMap(copy => {
      const fit = fittedCopy(copy);
      return fit ? [fit] : [];
    }))
    .sort((a, b) => b.bytes - a.bytes)
    .slice(0, DISK_COPIES_MAX);
}

/* The server drops a report it cannot read whole, and with it low and what went: what stays goes first instead. */
function carried(report: DiskReport, log: (line: string) => void): DiskReport {
  if (DiskReport.safeParse(report).success) return report;
  log('The disk report could not carry what stays; it goes without it.');
  delete report.kept;
  delete report.copies;
  return report;
}
