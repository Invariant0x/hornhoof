import { spawn, type ChildProcess, type SpawnOptions } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { chmodSync, chownSync, closeSync, constants, existsSync, mkdirSync, openSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { open } from 'node:fs/promises';
import { join, matchesGlob, relative, resolve, sep } from 'node:path';
import type { Command } from '@hornhoof/protocol';
import { repositoryFiles, type RepositoryFiles } from './agent-fs.js';
import type { JobUser } from './isolation.js';
import { declaringRepository, globBase, readWarmServices, servicesNeeded, WALK_ENTRIES, type WarmService } from './warm-declaration.js';

/* The test services repositories declare, kept warm once for the machine, and a piece of each for one run (#2091). The
   machine keeps a folder for each service, as its declaration names it; whichever node finds it down starts it, and the one
   that started it starts it again when it ends. A piece is named for the run's own and recorded with the process that owns
   it; a sweep drops those whose process is gone, on start and on a timer. */

export type WarmPiece = { env: Record<string, string>; drop(): Promise<void> };
/* files: how the node reads a repository, as the agents' user; a test passes its own. */
export type WarmOptions = { root: string; user: JobUser | null; sweepMs?: number; readyMs?: number; log?: (line: string) => void; files?: RepositoryFiles };

const READY_MS = 60_000;
const STEP_MS = 30_000;
const BUILD_MS = 15 * 60_000;
const SWEEP_MS = 5 * 60_000;
const PROBE_MS = 100;
const RESTART_MS = 500;
const STOP_MS = 5_000;
/* The most the node reads of one input of a build, and of all of them (#2242). */
const INPUT_BYTES = 64 * 1024 * 1024;
const INPUTS_BYTES = 256 * 1024 * 1024;
/* A node that runs as root with no agents' user runs nothing a repository declares (#2242). */
const NO_AGENT_USER = "Warm services need the agents' user on a node that runs as root: what a repository declares never runs as root.";
const PIECE = /^hh_[0-9a-f]{12}$/;
const OUTPUT_BYTES = 64 * 1024;
/* What enters a command's folder once the command is the agents' user: the system enters a spawn's folder before it takes
   the user, which would enter it as root, through any link in it (#2322). */
const ENTER = 'cd -- "$1" || exit 126; shift; exec "$@"';
/* How much of the end of a service's log the node reads when the service does not answer: the service writes the log, as
   much as it likes. */
const LOG_END_BYTES = 4096;

type Ran = { code: number | null; stdout: string; stderr: string };
/* Where a service is kept on the machine: home, the node's own records of it, and state within it, the service's own folder,
   which its commands write as the agent's user; and the repository its commands run in, the one that asked for it last. */
type Kept = { service: WarmService; home: string; state: string; repository: string };
type Started = { child: ChildProcess; stopping: boolean; since: number; failed?: string };
type Holder = { pid: number; born: string | undefined };

const RESTART_MAX_MS = 30_000;
const digestOf = (value: string | Buffer) => createHash('sha256').update(value).digest('hex');
const keyOf = (service: WarmService) => digestOf(JSON.stringify({ start: service.start ?? null, ready: service.ready ?? null, build: service.build ?? null, piece: service.piece })).slice(0, 12);
const pause = (ms: number) => new Promise(done => setTimeout(done, ms));

/* The end of a log, read from its end: a regular file only, through no link, with no wait on a pipe, and no more than
   LOG_END_BYTES of it however large it grew, so a service that writes without end neither stalls the node nor fills its
   memory (#2242, K3). */
async function logEnd(file: string): Promise<string> {
  const handle = await open(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const stat = await handle.stat();
    if (!stat.isFile()) return '';
    const length = Math.min(stat.size, LOG_END_BYTES);
    const { bytesRead, buffer } = await handle.read(Buffer.alloc(length), 0, length, stat.size - length);
    return buffer.subarray(0, bytesRead).toString('utf8');
  } finally { await handle.close(); }
}

function alive(pid: number): boolean {
  try { process.kill(pid, 0); return true; }
  catch (error) { return (error as NodeJS.ErrnoException).code === 'EPERM'; }
}

const withPlaces = (args: readonly string[], places: Record<string, string>) => args.map(arg => arg.replace(/\{(state|digest|piece)\}/g, (all, name: string) => places[name] ?? all));

/* When the system says a process was born, in its ticks since the machine started, or '' where it does not tell. An id comes
   back, as to the node of a container made anew; an id and a birth are one process. */
function bornAt(pid: number): string {
  try { const stat = readFileSync(`/proc/${pid}/stat`, 'utf8'); return stat.slice(stat.lastIndexOf(')') + 2).split(' ')[19] ?? ''; }
  catch { return ''; }
}

/* Whether the process a record names is still there; by its id alone where its birth is not recorded or not told. */
function runs(pid: number, born: string | undefined): boolean {
  if (!alive(pid)) return false;
  const now = bornAt(pid);
  return !born || !now || born === now;
}

/* The process a lock names. */
function holderOf(path: string): Holder {
  const [pid, born] = readFileSync(path, 'utf8').trim().split(' ');
  return { pid: Number(pid), born };
}

/* A lock no other process may take while the one it names lives; false while one does. A process asks only for what it does
   not hold, so a lock that names its own id was left by an earlier process with that id (#2230). */
function claim(path: string): boolean {
  const mine = `${process.pid} ${bornAt(process.pid)}`;
  for (let tries = 0; tries < 2; tries++) {
    try {
      const fd = openSync(path, 'wx', 0o600);
      writeFileSync(fd, mine); closeSync(fd);
      return true;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error;
      const held = holderOf(path);
      if (held.pid && held.pid !== process.pid && runs(held.pid, held.born)) return false;
      rmSync(path, { force: true });
    }
  }
  return false;
}

/* Why a declared command failed: the end of what it said, or its code. */
const why = (ran: Ran) => ran.stderr.trim().slice(-500) || `exit ${ran.code}`;

/* The files of the build's inputs, by their path in the repository: a glob is read only below the folders before it, and
   one that names a file with no pattern is that file. */
async function inputFiles(files: RepositoryFiles, repository: string, globs: readonly string[], signal: AbortSignal): Promise<string[]> {
  const listed: string[] = [];
  for (const base of new Set(globs.map(globBase))) listed.push(...await files.files(join(repository, base), repository, WALK_ENTRIES, signal));
  const found = listed.map(path => relative(repository, path).split(sep).join('/')).filter(file => globs.some(glob => matchesGlob(file, glob)));
  return [...new Set(found)].sort();
}

export class WarmServices {
  private readonly started = new Map<string, Started>();
  private readonly backoff = new Map<string, number>();
  private readonly ups = new Map<string, Promise<void>>();
  private readonly builds = new Map<string, Promise<void>>();
  /* The pieces this process owns, by the run they are for. */
  private readonly owned = new Map<string, Set<string>>();
  /* The sweeps going now: they run the services' own list and drop, and a node that leaves waits for them (#2322). */
  private readonly sweeps = new Set<Promise<number>>();
  private timer: NodeJS.Timeout | undefined;
  private closed = false;

  private readonly serviceUser: JobUser | null;
  private readonly files: RepositoryFiles;

  constructor(readonly options: WarmOptions) {
    this.serviceUser = options.user?.uid === process.getuid?.() ? null : options.user;
    this.files = options.files ?? repositoryFiles(this.serviceUser);
  }

  /* A node that runs as root with no agents' user to run them as runs no command a repository declares and reads no
     repository: they are the agents' own, and nothing of theirs runs as root, not even what an earlier node kept (#2242). */
  private inert(): boolean {
    return process.getuid?.() === 0 && !this.serviceUser;
  }

  /* The user whose services this node keeps, as their folders are named. */
  private ownUid(): number {
    return this.options.user?.uid ?? process.getuid?.() ?? 0;
  }

  async start(): Promise<void> {
    if (this.inert()) return;
    await this.sweep().catch(error => this.log(`warm services: sweep failed: ${String(error)}`));
    const every = this.options.sweepMs ?? SWEEP_MS;
    if (every > 0 && !this.timer) {
      this.timer = setInterval(() => { void this.sweep().catch(error => this.log(`warm services: sweep failed: ${String(error)}`)); }, every);
      this.timer.unref();
    }
  }

  /* The pieces a check in cwd of this command gets, one of each service it needs, and their variables; null when it needs none. */
  async pieceFor(cwd: string, command: readonly string[], owner: string, signal: AbortSignal): Promise<WarmPiece | null> {
    if (this.inert()) throw new Error(NO_AGENT_USER);
    /* A helper of the run's own reads its repository and goes as the run's pieces are made: what one repository holds up
       holds up no other run, and the run's signal ends its reads at once (#2242). */
    const files = this.options.files ?? repositoryFiles(this.serviceUser);
    try {
      return await this.piecesIn(files, cwd, command, owner, signal);
    } finally {
      if (files !== this.options.files) files.stop();
    }
  }

  private async piecesIn(files: RepositoryFiles, cwd: string, command: readonly string[], owner: string, signal: AbortSignal): Promise<WarmPiece | null> {
    const repository = await declaringRepository(files, cwd, signal);
    if (!repository) return null;
    const needed = await servicesNeeded(files, await readWarmServices(files, repository, signal), repository, cwd, command, signal);
    if (!needed.length) return null;
    const made: { kept: Kept; piece: string }[] = [];
    const drop = async () => {
      const errors: unknown[] = [];
      for (const { kept, piece } of made.splice(0).reverse()) await this.dropPiece(kept, piece, owner).catch(error => errors.push(error));
      if (errors.length) throw new AggregateError(errors, 'A piece of a warm service could not be dropped; the next sweep drops it.');
    };
    try {
      const env: Record<string, string> = {};
      for (const service of needed) {
        const kept = this.keep(service, repository);
        await this.up(kept, signal);
        const digest = await this.built(kept, files, signal);
        const piece = `hh_${randomBytes(6).toString('hex')}`;
        this.own(kept, piece, owner);
        made.push({ kept, piece });
        Object.assign(env, await this.create(kept, digest, piece, signal));
      }
      return { env, drop };
    } catch (error) {
      await drop().catch(() => {});
      throw error;
    }
  }

  /* Drops each piece no live process owns, of every service kept on the machine; the number it dropped. A node that is
     leaving sweeps no more. */
  async sweep(): Promise<number> {
    if (this.inert() || this.closed || !existsSync(this.options.root)) return 0;
    const going = this.sweepAll();
    this.sweeps.add(going);
    try { return await going; } finally { this.sweeps.delete(going); }
  }

  private async sweepAll(): Promise<number> {
    let dropped = 0;
    const mine = `-${this.ownUid()}`;
    for (const name of readdirSync(this.options.root)) {
      /* Only what is kept for the user this node runs commands as: one kept for another is not this node's to run. */
      if (!name.endsWith(mine)) continue;
      dropped += await this.sweepKept(join(this.options.root, name));
    }
    return dropped;
  }

  /* The sweep of one kept service: the number of its pieces dropped. Nothing is touched where the service cannot be read
     or does not list its pieces. */
  private async sweepKept(home: string): Promise<number> {
    const kept = await this.read(home);
    if (!kept) return 0;
    const listed = await this.run(kept, kept.service.piece.list, {}, STEP_MS);
    if (listed.code !== 0) return 0;
    const pieces = new Set(listed.stdout.split('\n').map(line => line.trim()).filter(line => PIECE.test(line)));
    let dropped = 0;
    for (const piece of pieces) {
      if (this.ownerLives(kept, piece)) continue;
      const ran = await this.run(kept, kept.service.piece.drop, { piece }, STEP_MS);
      if (ran.code === 0) { rmSync(join(kept.home, 'owners', piece), { force: true }); dropped++; }
    }
    this.forgetOwners(kept, pieces);
    return dropped;
  }

  /* Removes the records of owners that are gone, of pieces the service no longer lists. */
  private forgetOwners(kept: Kept, listed: ReadonlySet<string>): void {
    const owners = join(kept.home, 'owners');
    if (!existsSync(owners)) return;
    for (const piece of readdirSync(owners)) if (!listed.has(piece) && !this.ownerLives(kept, piece)) rmSync(join(owners, piece), { force: true });
  }

  /* Stops sweeping; stopServices: also the services this process started, as a node that leaves the machine does. */
  async close({ stopServices }: { stopServices: boolean }): Promise<void> {
    this.closed = true;
    clearInterval(this.timer); this.timer = undefined;
    /* A sweep still going lists and drops through the services: the node lets them go, or stops them, after it ends. */
    await Promise.allSettled([...this.sweeps]);
    /* Left up, it is no longer this process's to start again: whichever node finds it down next starts it. */
    if (!stopServices) {
      for (const [home, started] of this.started) { started.stopping = true; started.child.unref(); this.letGoOfStart(home, started); }
      this.started.clear();
    } else await Promise.all([...this.started.keys()].map(home => this.stopService(home)));
    this.files.stop();
  }

  private async stopService(home: string): Promise<void> {
    const started = this.started.get(home);
    if (!started) return;
    this.started.delete(home);
    started.stopping = true;
    const { child } = started;
    const ended = new Promise(done => { if (child.exitCode !== null || child.signalCode !== null) done(null); else child.once('exit', done); });
    try { process.kill(-child.pid!, 'SIGTERM'); } catch { /* It ended. */ }
    const timer = setTimeout(() => { try { process.kill(-child.pid!, 'SIGKILL'); } catch { /* It ended. */ } }, STOP_MS);
    await ended; clearTimeout(timer);
    this.letGoOfStart(home, started);
  }

  /* The start of a service this process was on goes, unless its spawn failed: that let go of it as it failed, and another
     process may hold it by now. */
  private letGoOfStart(home: string, started: Started): void {
    if (!started.failed) rmSync(join(home, 'supervisor'), { force: true });
  }

  private log(line: string): void { this.options.log?.(line); }

  /* The service's folder on the machine, and the repository its commands run in from now. */
  private keep(service: WarmService, repository: string): Kept {
    const home = join(this.options.root, `${service.id}-${keyOf(service)}-${this.ownUid()}`), state = join(home, 'service');
    mkdirSync(join(home, 'owners'), { recursive: true, mode: 0o700 });
    if (!existsSync(state)) {
      mkdirSync(state, { mode: 0o700 });
      if (this.serviceUser) chownSync(state, this.serviceUser.uid, this.serviceUser.gid);
    }
    const record = join(home, `service.${process.pid}.json`);
    writeFileSync(record, JSON.stringify({ service, repository }), { mode: 0o600 });
    renameSync(record, join(home, 'service.json'));
    this.allowStateAccess(home);
    return { service, home, state, repository };
  }

  private allowStateAccess(home: string): void {
    const user = this.serviceUser;
    if (!user) return;
    // Older nodes created the record with the default file mode.
    chmodSync(join(home, 'service.json'), 0o600);
    for (const dir of [this.options.root, home]) {
      chownSync(dir, -1, user.gid);
      chmodSync(dir, 0o710);
    }
  }

  private async read(home: string): Promise<Kept | null> {
    try {
      const { service, repository } = JSON.parse(readFileSync(join(home, 'service.json'), 'utf8')) as Pick<Kept, 'service' | 'repository'>;
      /* The sweep and a restart wait on no repository for longer than a step. */
      if (!await this.files.entry(repository, AbortSignal.timeout(STEP_MS))) return null;
      this.allowStateAccess(home);
      return { service, home, state: join(home, 'service'), repository };
    } catch { return null; }
  }

  /* The record of the piece's owner is written whole under a name of its own and then renamed, as keep() writes the
     service's: a sweep of another node that reads it meanwhile would take a half one for a gone owner, forget it and drop
     the piece from under the run (#2322). */
  private own(kept: Kept, piece: string, owner: string): void {
    const record = join(kept.home, `owner.${process.pid}.${piece}.json`);
    writeFileSync(record, JSON.stringify({ pid: process.pid, born: bornAt(process.pid), owner }));
    renameSync(record, join(kept.home, 'owners', piece));
    const pieces = this.owned.get(owner) ?? new Set<string>();
    pieces.add(`${kept.home}\0${piece}`); this.owned.set(owner, pieces);
  }

  private ownerLives(kept: Kept, piece: string): boolean {
    try {
      const { pid, born, owner } = JSON.parse(readFileSync(join(kept.home, 'owners', piece), 'utf8')) as { pid: number; born?: string; owner: string };
      if (pid !== process.pid) return runs(pid, born);
      return this.owned.get(owner)?.has(`${kept.home}\0${piece}`) ?? false;
    } catch { return false; }
  }

  private async dropPiece(kept: Kept, piece: string, owner: string): Promise<void> {
    const pieces = this.owned.get(owner);
    pieces?.delete(`${kept.home}\0${piece}`);
    if (pieces && !pieces.size) this.owned.delete(owner);
    const ran = await this.run(kept, kept.service.piece.drop, { piece }, STEP_MS);
    if (ran.code !== 0) throw new Error(`${kept.service.id} could not drop ${piece}: ${why(ran)}.`);
    rmSync(join(kept.home, 'owners', piece), { force: true });
  }

  /* What making a piece of the digest's build ran. A clean-up of the project may have taken away what the build made: a
     piece that fails is tried once more after the build is made again, under its lock and the build's own time (#2242). */
  private async making(kept: Kept, digest: string, piece: string, signal: AbortSignal): Promise<Ran> {
    const make = () => this.run(kept, kept.service.piece.create, { digest, piece }, STEP_MS, signal);
    const ran = await make();
    if (ran.code === 0 || !kept.service.build || signal.aborted) return ran;
    rmSync(join(kept.home, 'builds', `${digest}.done`), { force: true });
    await this.buildFor(kept, digest, signal);
    return make();
  }

  private async create(kept: Kept, digest: string, piece: string, signal: AbortSignal): Promise<Record<string, string>> {
    const ran = await this.making(kept, digest, piece, signal);
    if (ran.code !== 0) throw new Error(`${kept.service.id} could not make a piece: ${why(ran)}.`);
    const env: Record<string, string> = {};
    for (const line of ran.stdout.split('\n').filter(Boolean)) {
      const at = line.indexOf('='), name = line.slice(0, at);
      if (at < 1 || !kept.service.piece.env.includes(name)) throw new Error(`${name || line.slice(0, 64)} is not a variable ${kept.service.id} declares.`);
      env[name] = line.slice(at + 1);
    }
    return env;
  }

  /* Up for the machine: answering, or started by this process, or by another one still alive, and answering in time. */
  private up(kept: Kept, signal: AbortSignal): Promise<void> {
    const pending = this.ups.get(kept.home);
    if (pending) return pending;
    const going = this.bringUp(kept, signal).finally(() => this.ups.delete(kept.home));
    this.ups.set(kept.home, going);
    return going;
  }

  private async bringUp(kept: Kept, signal: AbortSignal): Promise<void> {
    if (!kept.service.start) return;
    let said = await this.ready(kept);
    if (said.code === 0) return;
    const launched = this.takesStart(kept.home);
    if (launched) this.launch(kept);
    const readyMs = this.options.readyMs ?? READY_MS, until = Date.now() + readyMs;
    while (Date.now() < until) {
      signal.throwIfAborted();
      said = await this.ready(kept);
      if (said.code === 0) return;
      await pause(PROBE_MS);
    }
    const silence = await this.silence(kept);
    /* One that never answers is not left running for nothing: the next run starts it again. */
    if (launched) await this.stopService(kept.home);
    throw new Error(`${kept.service.id} did not answer within ${readyMs / 1000} s. Its ready check: ${why(said)}. ${silence}`);
  }

  /* Whether this run is the one to start the service: this process is not on it, or what it was on could not even be
     spawned, and no other live process holds its start. */
  private takesStart(home: string): boolean {
    if (this.started.get(home)?.failed) this.started.delete(home);
    return !this.started.has(home) && claim(join(home, 'supervisor'));
  }

  private release(home: string): void {
    this.started.delete(home);
    rmSync(join(home, 'supervisor'), { force: true });
  }

  private ready(kept: Kept): Promise<Ran> {
    return this.run(kept, kept.service.ready!, {}, STEP_MS);
  }

  /* Where to look when a service does not answer: what it wrote, when this process starts it, else who holds its start. */
  private async silence(kept: Kept): Promise<string> {
    const started = this.started.get(kept.home);
    if (started?.failed) return `It could not start: ${started.failed}.`;
    if (started) return `Its log ends: ${(await logEnd(join(kept.home, 'service.log')).catch(() => '')).trim().slice(-500) || 'nothing'}`;
    try { return `Process ${holderOf(join(kept.home, 'supervisor')).pid} holds its start.`; } catch { return 'No process holds its start.'; }
  }

  /* Starts the service for the machine and starts it again whenever it ends, until this process closes. */
  private launch(kept: Kept): void {
    const start = kept.service.start!;
    const log = openSync(join(kept.home, 'service.log'), 'a', 0o600);
    const [program, args, options] = this.spawnFor(kept, start, {});
    const child = spawn(program, args, { ...options, detached: true, stdio: ['ignore', log, log] });
    closeSync(log);
    const started: Started = { child, stopping: false, since: Date.now() };
    this.started.set(kept.home, started);
    /* What could not even be spawned holds no start, so the next run of any process on the machine starts it (#2242); this
       process keeps why, for the run that waits on it. */
    child.once('error', error => {
      started.failed = error.message;
      if (this.started.get(kept.home) === started) rmSync(join(kept.home, 'supervisor'), { force: true });
      this.log(`warm services: ${kept.service.id} could not start: ${error.message}`);
    });
    child.once('exit', () => {
      if (started.stopping || this.closed) return;
      /* One that keeps ending at once is started again less and less often, up to twice a minute. */
      const wait = Date.now() - started.since > 60_000 ? RESTART_MS : Math.min(RESTART_MAX_MS, (this.backoff.get(kept.home) ?? RESTART_MS / 2) * 2);
      this.backoff.set(kept.home, wait);
      this.log(`warm services: ${kept.service.id} ended; starting it again in ${wait / 1000} s.`);
      setTimeout(() => { void this.startAgain(kept, started).catch(error => { this.release(kept.home); this.log(`warm services: ${kept.service.id} could not start: ${String(error)}`); }); }, wait).unref();
    });
  }

  /* Starts a service that ended again, from what the run that asked for it last says of it: the repository it was started
     from may be gone (#2242). With none left it is let go, and the next run starts it. */
  private async startAgain({ home, service }: Kept, ended: Started): Promise<void> {
    if (this.closed) return;
    const current = await this.read(home);
    if (this.closed || this.started.get(home) !== ended) return;
    if (current) { this.launch(current); return; }
    this.release(home);
    this.log(`warm services: ${service.id} has no repository left to start from; the next run starts it.`);
  }

  /* The digest of the build's inputs in the run's repository, built once for the machine. */
  private async built(kept: Kept, files: RepositoryFiles, signal: AbortSignal): Promise<string> {
    const build = kept.service.build;
    if (!build) return '';
    const inputs = await inputFiles(files, kept.repository, build.inputs, signal);
    const sums = await files.digests(inputs.map(file => join(kept.repository, file)), kept.repository, INPUT_BYTES, INPUTS_BYTES, signal);
    const digest = digestOf(inputs.map((file, i) => `${file}\0${sums[i]}`).join('\0'));
    await this.buildFor(kept, digest, signal);
    return digest;
  }

  /* The build of the digest, one at a time in this process; it ends at once when it is made. */
  private buildFor(kept: Kept, digest: string, signal: AbortSignal): Promise<void> {
    const key = `${kept.home}\0${digest}`;
    let pending = this.builds.get(key);
    if (!pending) {
      pending = this.buildOnce(kept, digest, signal).finally(() => this.builds.delete(key));
      this.builds.set(key, pending);
    }
    return pending;
  }

  private async buildOnce(kept: Kept, digest: string, signal: AbortSignal): Promise<void> {
    const dir = join(kept.home, 'builds'), done = join(dir, `${digest}.done`), lock = join(dir, `${digest}.lock`);
    mkdirSync(dir, { recursive: true, mode: 0o700 });
    for (const until = Date.now() + BUILD_MS; !existsSync(done); await pause(PROBE_MS)) {
      signal.throwIfAborted();
      if (Date.now() > until) throw new Error(`${kept.service.id} was not built within ${BUILD_MS / 60_000} min.`);
      if (!claim(lock)) continue;
      try {
        const ran = await this.run(kept, kept.service.build!.command, { digest }, BUILD_MS, signal);
        if (ran.code !== 0) throw new Error(`${kept.service.id} could not be built: ${why(ran)}.`);
        writeFileSync(done, '');
      } finally { rmSync(lock, { force: true }); }
    }
  }

  /* How a declared command is spawned: in its folder of the repository, as the agents' user. One the node runs as another
     user starts in / and enters its folder through ENTER once it is that user. */
  private spawnFor(kept: Kept, command: Command, places: Record<string, string>): [string, string[], SpawnOptions] {
    const cwd = resolve(kept.repository, command.cwd);
    if (relative(kept.repository, cwd).startsWith('..')) throw new Error(`A command of ${kept.service.id} runs outside its repository.`);
    const args = withPlaces(command.args, { ...places, state: kept.state });
    const env = { PATH: process.env.PATH ?? '/usr/local/bin:/usr/bin:/bin', LANG: 'C.UTF-8' };
    const as = this.serviceUser;
    if (!as) return [command.program, args, { cwd, env }];
    return ['/bin/sh', ['-c', ENTER, 'sh', cwd, command.program, ...args], { cwd: '/', env, uid: as.uid, gid: as.gid }];
  }

  /* A declared command to its end, or until ms or the run's signal stop it. */
  private run(kept: Kept, command: Command, places: Record<string, string>, ms: number, signal?: AbortSignal): Promise<Ran> {
    return new Promise((done, fail) => {
      const [program, args, options] = this.spawnFor(kept, command, places);
      const child = spawn(program, args, { ...options, detached: true, stdio: ['ignore', 'pipe', 'pipe'] });
      let stdout = '', stderr = '';
      child.stdout.on('data', chunk => { if (stdout.length < OUTPUT_BYTES) stdout += String(chunk); });
      child.stderr.on('data', chunk => { if (stderr.length < OUTPUT_BYTES) stderr += String(chunk); });
      const stop = () => { try { process.kill(-child.pid!, 'SIGKILL'); } catch { /* It ended. */ } };
      const timer = setTimeout(stop, ms);
      signal?.addEventListener('abort', stop, { once: true });
      child.once('error', error => { clearTimeout(timer); fail(error); });
      child.once('close', code => { clearTimeout(timer); signal?.removeEventListener('abort', stop); done({ code, stdout, stderr }); });
    });
  }
}

