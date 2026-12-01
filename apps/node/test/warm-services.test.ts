import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { appendFileSync, chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, statSync, symlinkSync, truncateSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterAll, afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
import { repositoryFiles } from '../src/agent-fs.js';
import { WARM_SERVICES, type WarmServices as Declaration } from '../src/warm-declaration.js';
import { WarmServices } from '../src/warm-services.js';
import { eventually } from '../../../test-support/eventually.mjs';

/* #2091: the services a repository declares for its tests, kept warm once for the machine, and a piece of each for a run. */

const FAKE = fileURLToPath(new URL('./fakes/warm-service.mjs', import.meta.url));
const OWNER = fileURLToPath(new URL('./fakes/warm-owner.ts', import.meta.url));
const fake = (what: string, ...args: string[]) => ({ program: process.execPath, args: [FAKE, what, '{state}', ...args], cwd: '.' });
const VITEST = ['node', '/repo/node_modules/vitest/vitest.mjs', 'run'];

const cleanups: (() => void | Promise<void>)[] = [];
afterEach(async () => { for (const clean of cleanups.splice(0).reverse()) await clean(); });

/* Every process the fake service started as, in any test of this file; each leads its own group. None outlives the file,
   as one a test leaves up, like a node that leaves its services up does, would outlive the run (#2242). */
const services: number[] = [];
const alive = (pid: number) => {
  try { process.kill(pid, 0); } catch { return false; }
  /* One that ended stays until its parent hears of it. */
  const stat = `/proc/${pid}/stat`;
  return !existsSync(stat) || !/\) Z /.test(readFileSync(stat, 'utf8'));
};
afterAll(() => { expect(services.filter(alive)).toEqual([]); });

function declaration(over: Partial<Declaration['services'][number]> = {}): Declaration {
  return { version: 1, services: [{
    id: 'db', start: fake('start'), ready: fake('ready'),
    build: { inputs: ['apps/server/drizzle/**'], command: fake('build', '{digest}') },
    piece: { create: fake('create', '{digest}', '{piece}'), drop: fake('drop', '{piece}'), list: fake('list'), env: ['FAKE_PIECE', 'FAKE_URL'] },
    uses: { programs: ['vitest'], files: ['apps/server/test/**/*.test.ts'], without: ['apps/server/test/pure/**'] },
    ...over,
  }] };
}

/* A repository that declares the fake service, with a test file that needs it, one that does not, and its inputs. */
function repository(declared = declaration()) {
  const dir = mkdtempSync(join(tmpdir(), 'hh-warm-repo-'));
  cleanups.push(() => rmSync(dir, { recursive: true, force: true }));
  for (const file of ['apps/server/test/a.test.ts', 'apps/server/test/pure/b.test.ts', 'apps/server/drizzle/0001.sql', 'apps/node/test/c.test.ts']) {
    mkdirSync(join(dir, file, '..'), { recursive: true });
    writeFileSync(join(dir, file), `// ${file}\n`);
  }
  mkdirSync(join(dir, '.git'));
  mkdirSync(join(dir, '.hornhoof'));
  writeFileSync(join(dir, WARM_SERVICES), JSON.stringify(declared));
  return { dir, server: join(dir, 'apps/server') };
}

/* The processes the fake service started as, in every folder of the machine; each leads its own group. */
const startedIn = (root: string) => readdirSync(root).map(name => join(root, name, 'service', 'starts')).filter(file => existsSync(file))
  .flatMap(file => readFileSync(file, 'utf8').split('\n').filter(Boolean).map(Number));

/* The machine's folder for warm services, and the node's services in it. */
function machine(options: Partial<ConstructorParameters<typeof WarmServices>[0]> = {}) {
  const root = mkdtempSync(join(tmpdir(), 'hh-warm-machine-'));
  const warm = new WarmServices({ root, user: null, sweepMs: 0, ...options });
  cleanups.push(async () => {
    await warm.close({ stopServices: true });
    for (const pid of startedIn(root)) {
      services.push(pid);
      try { process.kill(-pid, 'SIGKILL'); } catch { /* It ended. */ }
      await eventually(() => !alive(pid));
    }
    /* close waits for a sweep still going (#2322); a command a service left running may still write into the folder, so it
       is taken away again until it is empty. */
    rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 });
  });
  /* The service's own folder, {state}, in the node's records of it. */
  const state = () => { const [name] = readdirSync(root).filter(entry => entry.startsWith('db-')); return join(root, name!, 'service'); };
  const lines = (file: string) => existsSync(join(state(), file)) ? readFileSync(join(state(), file), 'utf8').split('\n').filter(Boolean) : [];
  const pieces = () => existsSync(join(state(), 'pieces')) ? readdirSync(join(state(), 'pieces')).sort() : [];
  return { root, warm, state, lines, pieces };
}

const signal = () => new AbortController().signal;

/* The test learns each time the code looks whether a file is there, as a build's waiter does before each try of its lock. */
const looks = vi.hoisted(() => ({ path: '', seen: 0, heard: (() => {}) as (seen: number) => void }));
/* A text the code writes that holds this mark is written in two halves, and the test looks at the machine between them, as
   a sweep of another node may at that moment (#2322). */
const halves = vi.hoisted(() => ({ mark: '', between: (() => {}) as () => void }));
vi.mock('node:fs', async original => {
  const fs = await original<typeof import('node:fs')>();
  return { ...fs, existsSync: (path: import('node:fs').PathLike) => {
    const there = fs.existsSync(path);
    if (looks.path && String(path) === looks.path) looks.heard(++looks.seen);
    return there;
  }, writeFileSync: (...[file, data, options]: Parameters<typeof fs.writeFileSync>) => {
    if (!halves.mark || typeof data !== 'string' || !data.includes(halves.mark)) return fs.writeFileSync(file, data, options);
    const half = data.length >> 1;
    fs.writeFileSync(file, data.slice(0, half), options);
    halves.between();
    fs.appendFileSync(file, data.slice(half));
  } };
});
/* Until the code has looked for a file so many times. */
function looked(path: string, times: number): Promise<void> {
  Object.assign(looks, { path, seen: 0 });
  onTestFinished(() => { Object.assign(looks, { path: '', heard: () => {} }); });
  return new Promise(resolve => { looks.heard = seen => { if (seen === times) resolve(); }; });
}
/* Until a thing is so, as the code makes it in its own time: no limit but the run's own. */
async function until(so: () => boolean): Promise<void> {
  while (!so()) await new Promise(resolve => setTimeout(resolve, 20));
}

/* A process of the machine that is not this node, alive until the test ends; born: when the system says it was, as the
   node reads it where the system tells. */
function otherProcess(): number {
  const child = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { stdio: 'ignore' });
  cleanups.push(() => { child.kill('SIGKILL'); });
  return child.pid!;
}
const born = (pid: number) => { const stat = readFileSync(`/proc/${pid}/stat`, 'utf8'); return stat.slice(stat.lastIndexOf(')') + 2).split(' ')[19]!; };
/* The id of a process that has ended. */
const ended = () => spawnSync(process.execPath, ['-e', '']).pid;
const noProc = !existsSync('/proc/self/stat');

/* A machine whose service ran once and was left down, with its folder of the node's records. */
async function ranBefore(readyMs?: number) {
  const repo = repository(), m = machine();
  await (await m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-before', signal()))!.drop();
  const home = dirname(m.state());
  await m.warm.close({ stopServices: true });
  const warm = new WarmServices({ root: m.root, user: null, sweepMs: 0, ...(readyMs ? { readyMs } : {}) });
  cleanups.push(() => warm.close({ stopServices: true }));
  const run = (signalled = signal()) => warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-after', signalled);
  return { ...m, home, run };
}

describe('warm test services (#2091)', () => {
  it.skipIf(process.getuid?.() !== 0)('runs with a separate job uid and keeps supervisor records private', async () => {
    const repo = repository();
    chmodSync(repo.dir, 0o755);
    const m = machine({ user: { uid: 1000, gid: 1000 } });
    const piece = await m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-uid', AbortSignal.timeout(8000));
    expect(piece?.env.FAKE_PIECE).toBeTruthy();
    expect(statSync(m.state()).uid).toBe(1000);
    expect(statSync(join(dirname(m.state()), 'service.json')).mode & 0o077).toBe(0);
    await piece?.drop();
  });

  it('gives two runs at once their own pieces of one service it starts once', async () => {
    const repo = repository(), m = machine();
    const [one, two] = await Promise.all([
      m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal()),
      m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-2', signal()),
    ]);
    expect(one?.env.FAKE_PIECE).toMatch(/^hh_[0-9a-f]{12}$/);
    expect(two?.env.FAKE_PIECE).toMatch(/^hh_[0-9a-f]{12}$/);
    expect(one!.env.FAKE_PIECE).not.toBe(two!.env.FAKE_PIECE);
    expect(one!.env.FAKE_URL).toBe(`fake://${one!.env.FAKE_PIECE}`);
    expect(m.lines('starts')).toHaveLength(1);
    expect(m.pieces()).toEqual([one!.env.FAKE_PIECE, two!.env.FAKE_PIECE].sort());
  });

  it('drops a run\'s piece when the run ends, and keeps the service warm for the next one', async () => {
    const repo = repository(), m = machine();
    const piece = await m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal());
    await piece!.drop();
    expect(m.pieces()).toEqual([]);
    expect(m.lines('dropped')).toEqual([piece!.env.FAKE_PIECE]);
    const next = await m.warm.pieceFor(repo.server, [...VITEST], 'lease-2', signal());
    expect(next?.env.FAKE_PIECE).toMatch(/^hh_/);
    expect(m.lines('starts')).toHaveLength(1);
  });

  it('gives a run only the variables the service declares, and drops a piece whose making printed others', async () => {
    const repo = repository(declaration({ piece: { ...declaration().services[0]!.piece, env: ['FAKE_PIECE'] } })), m = machine();
    await expect(m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal())).rejects.toThrow(/FAKE_URL is not a variable db declares/);
    expect(m.pieces()).toEqual([]);
  });

  it('needs no service for a program or test file the declaration does not name, and starts none', async () => {
    const repo = repository(), m = machine();
    expect(await m.warm.pieceFor(repo.server, ['node', '/repo/node_modules/typescript/bin/tsc', '--noEmit'], 'lease-1', signal())).toBeNull();
    expect(await m.warm.pieceFor(repo.server, [...VITEST, 'test/pure/b.test.ts'], 'lease-2', signal())).toBeNull();
    expect(await m.warm.pieceFor(join(repo.dir, 'apps/node'), [...VITEST], 'lease-3', signal())).toBeNull();
    expect(await m.warm.pieceFor(tmpdir(), [...VITEST], 'lease-4', signal())).toBeNull();
    expect(readdirSync(m.root)).toEqual([]);
  });

  it('answers a run that needs no service at once while the service is still coming up', async () => {
    const never = { program: process.execPath, args: ['-e', 'process.exit(1)'], cwd: '.' };
    const repo = repository(declaration({ ready: never })), m = machine(), stop = new AbortController();
    let ended = false;
    const waiting = m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-1', stop.signal).finally(() => { ended = true; });
    waiting.catch(() => {});
    expect(await m.warm.pieceFor(repo.server, ['node', '/repo/node_modules/typescript/bin/tsc', '--noEmit'], 'lease-2', signal())).toBeNull();
    expect(await m.warm.pieceFor(repo.server, [...VITEST, 'test/pure/b.test.ts'], 'lease-3', signal())).toBeNull();
    /* Both were answered while the first run still waits for the service. */
    expect(ended).toBe(false);
    stop.abort();
    await expect(waiting).rejects.toThrow(/aborted/);
  });

  it('gives pieces of a service with nothing to start from its build alone', async () => {
    const made = { program: process.execPath, args: ['-e', 'process.stdout.write(`FAKE_PIECE=${process.argv[1]}\\nFAKE_URL=file://${process.argv[2]}\\n`)', '{piece}', '{state}/{digest}'], cwd: '.' };
    const none = { program: process.execPath, args: ['-e', ''], cwd: '.' };
    const repo = repository(declaration({ start: undefined, ready: undefined, piece: { create: made, drop: none, list: none, env: ['FAKE_PIECE', 'FAKE_URL'] } })), m = machine();
    const piece = await m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal());
    const [digest] = m.lines('builds');
    expect(piece?.env.FAKE_URL).toBe(`file://${m.state()}/${digest}`);
    expect(m.lines('starts')).toEqual([]);
  });

  it('builds once for a digest however many runs ask, and once more when an input changes', async () => {
    const repo = repository(), m = machine();
    const first = await Promise.all([1, 2, 3].map(n => m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], `lease-${n}`, signal())));
    expect(m.lines('builds')).toHaveLength(1);
    await Promise.all(first.map(piece => piece!.drop()));
    writeFileSync(join(repo.dir, 'apps/server/drizzle/0002.sql'), 'create table t();\n');
    await Promise.all([4, 5].map(n => m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], `lease-${n}`, signal())));
    const builds = m.lines('builds');
    expect(builds).toHaveLength(2);
    expect(builds[0]).not.toBe(builds[1]);
    expect(builds.every(digest => /^[0-9a-f]{64}$/.test(digest))).toBe(true);
  });

  it('builds from an input named as a plain file, and again when that file changes', async () => {
    const repo = repository(declaration({ build: { inputs: ['apps/server/drizzle/0001.sql', 'apps/server/missing.json'], command: fake('build', '{digest}') } }));
    const m = machine();
    await (await m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal()))!.drop();
    writeFileSync(join(repo.dir, 'apps/server/drizzle/0001.sql'), 'create table t();\n');
    await (await m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-2', signal()))!.drop();
    const builds = m.lines('builds');
    expect(builds).toHaveLength(2);
    expect(builds[0]).not.toBe(builds[1]);
  });

  it('starts the service again when it dies', async () => {
    const repo = repository(), m = machine();
    await m.warm.pieceFor(repo.server, [...VITEST], 'lease-1', signal());
    const [pid] = m.lines('starts');
    process.kill(Number(pid), 'SIGKILL');
    await eventually(() => m.lines('starts').length === 2);
    const piece = await m.warm.pieceFor(repo.server, [...VITEST], 'lease-2', signal());
    expect(piece?.env.FAKE_PIECE).toMatch(/^hh_/);
  });

  /* #2242: a project's clean-up may take away a build the node keeps as made. */
  it('builds again, under the build\'s own time, what a piece can no longer be made from', async () => {
    const repo = repository(), m = machine();
    await (await m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal()))!.drop();
    const [digest] = m.lines('builds');
    rmSync(join(m.state(), 'templates', digest!));
    const piece = await m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-2', signal());
    expect(piece?.env.FAKE_PIECE).toMatch(/^hh_/);
    expect(m.lines('builds')).toEqual([digest, digest]);
    await piece!.drop();
    rmSync(join(m.state(), 'templates', digest!));
    const both = await Promise.all([3, 4].map(n => m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], `lease-${n}`, signal())));
    expect(both.map(one => one?.env.FAKE_PIECE)).toEqual([expect.stringMatching(/^hh_/), expect.stringMatching(/^hh_/)]);
    expect(new Set(m.lines('builds'))).toEqual(new Set([digest]));
  });

  it('builds once more for a piece that cannot be made, and then says why', async () => {
    const create = { program: process.execPath, args: ['-e', 'console.error("no room for a piece"); process.exit(7)'], cwd: '.' };
    const repo = repository(declaration({ piece: { ...declaration().services[0]!.piece, create } })), m = machine();
    await expect(m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal())).rejects.toThrow(/db could not make a piece: no room for a piece/);
    expect(m.lines('builds')).toHaveLength(2);
    expect(m.pieces()).toEqual([]);
  });

  /* #2242: the repository a service was first started from may be gone when it ends. */
  it('starts a dead service again from the repository that asked last, when its first one is gone', async () => {
    const first = repository(), second = repository(), m = machine();
    await (await m.warm.pieceFor(first.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal()))!.drop();
    rmSync(first.dir, { recursive: true, force: true });
    process.kill(Number(m.lines('starts')[0]), 'SIGKILL');
    const piece = await m.warm.pieceFor(second.server, [...VITEST, 'test/a.test.ts'], 'lease-2', signal());
    expect(piece?.env.FAKE_PIECE).toMatch(/^hh_/);
    expect(m.lines('starts')).toHaveLength(2);
  });

  it('lets go of a dead service none of whose repositories is left, and the next run starts it', async () => {
    const logged: string[] = [];
    const first = repository(), m = machine({ log: line => { logged.push(line); } });
    await (await m.warm.pieceFor(first.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal()))!.drop();
    const lock = join(dirname(m.state()), 'supervisor');
    rmSync(first.dir, { recursive: true, force: true });
    process.kill(Number(m.lines('starts')[0]), 'SIGKILL');
    /* The node says what came of starting it again: it could not, as there is nowhere left to start it from. */
    await eventually(() => logged.some(line => /could not start|no repository/.test(line)));
    expect(existsSync(lock)).toBe(false);
    const second = repository();
    const piece = await m.warm.pieceFor(second.server, [...VITEST, 'test/a.test.ts'], 'lease-2', signal());
    expect(piece?.env.FAKE_PIECE).toMatch(/^hh_/);
    expect(m.lines('starts')).toHaveLength(2);
  });

  it('starts a service whose restart could not be spawned again for the next run, from its repository', async () => {
    const logged: string[] = [];
    const declared = declaration({ start: { program: './svc', args: ['{state}'], cwd: '.' } });
    const withProgram = () => {
      const repo = repository(declared);
      writeFileSync(join(repo.dir, 'svc'), `#!/bin/sh\nexec "${process.execPath}" "${FAKE}" start "$1"\n`, { mode: 0o755 });
      return repo;
    };
    const first = withProgram(), m = machine({ log: line => { logged.push(line); } });
    await (await m.warm.pieceFor(first.server, [...VITEST, 'test/a.test.ts'], 'lease-1', signal()))!.drop();
    rmSync(join(first.dir, 'svc'));
    process.kill(Number(m.lines('starts')[0]), 'SIGKILL');
    await eventually(() => logged.some(line => /could not start/.test(line)));
    /* What could not even be spawned holds no start: a node of another process on the machine may start it now. */
    expect(existsSync(join(dirname(m.state()), 'supervisor'))).toBe(false);
    const second = withProgram();
    const piece = await m.warm.pieceFor(second.server, [...VITEST, 'test/a.test.ts'], 'lease-2', signal());
    expect(piece?.env.FAKE_PIECE).toMatch(/^hh_/);
    expect(m.lines('starts')).toHaveLength(2);
  });

  it('fails a run whose service does not answer in time, and makes no piece of it', async () => {
    const never = { program: process.execPath, args: ['-e', 'process.exit(1)'], cwd: '.' };
    const repo = repository(declaration({ ready: never })), m = machine({ readyMs: 300 });
    await expect(m.warm.pieceFor(repo.server, [...VITEST], 'lease-1', signal())).rejects.toThrow(/db did not answer within 0\.3 s\. Its ready check: exit 1\./);
    expect(m.pieces()).toEqual([]);
  });

  it('says why a service did not answer: what its ready check said, and what it wrote as it started', async () => {
    /* The node's clock stands until the service has written why it could not start; then its wait for an answer ends. */
    vi.useFakeTimers({ toFake: ['Date'] });
    onTestFinished(() => { vi.useRealTimers(); });
    const start = { program: process.execPath, args: ['-e', 'console.error("no database program here"); process.exit(1)'], cwd: '.' };
    const ready = { program: process.execPath, args: ['-e', 'console.error("nothing listens"); process.exit(2)'], cwd: '.' };
    const repo = repository(declaration({ start, ready })), m = machine({ readyMs: 3_000 });
    const run = m.warm.pieceFor(repo.server, [...VITEST], 'lease-1', signal());
    run.catch(() => {});
    const log = () => { const [home] = readdirSync(m.root).filter(entry => entry.startsWith('db-')); return home ? join(m.root, home, 'service.log') : ''; };
    await until(() => existsSync(log()) && readFileSync(log(), 'utf8').includes('no database program here'));
    vi.setSystemTime(Date.now() + 3_000);
    await expect(run).rejects.toThrow(/db did not answer within 3 s\. Its ready check: nothing listens\. Its log ends: [\s\S]*no database program here/);
  });

  /* A service writes its log, as much as it likes: the node, root on a personal machine, reads only its end, whatever its
     size (#2242, K3). */
  it('says what a service wrote last however large its log grew, reading only the end of it', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    onTestFinished(() => { vi.useRealTimers(); });
    const start = { program: process.execPath, args: ['-e', 'console.error("no database program here"); process.exit(1)'], cwd: '.' };
    const ready = { program: process.execPath, args: ['-e', 'process.exit(2)'], cwd: '.' };
    const repo = repository(declaration({ start, ready })), m = machine({ readyMs: 3_000 });
    const run = m.warm.pieceFor(repo.server, [...VITEST], 'lease-1', signal());
    run.catch(() => {});
    const log = () => { const [home] = readdirSync(m.root).filter(entry => entry.startsWith('db-')); return home ? join(m.root, home, 'service.log') : ''; };
    await until(() => existsSync(log()) && readFileSync(log(), 'utf8').includes('no database program here'));
    /* Larger than one read of the whole file can hold; sparse, so the test writes next to nothing. */
    truncateSync(log(), 2.5 * 2 ** 30);
    appendFileSync(log(), 'the last words\n');
    vi.setSystemTime(Date.now() + 3_000);
    await expect(run).rejects.toThrow(/db did not answer within 3 s\. Its ready check: exit 2\. Its log ends: [\s\S]*(the last words|no database program here)/);
  });

  it('says a service whose program is not there could not start', async () => {
    const repo = repository(declaration({ start: { program: 'hh-no-such-program', args: [], cwd: '.' } })), m = machine({ readyMs: 1_000 });
    await expect(m.warm.pieceFor(repo.server, [...VITEST], 'lease-1', signal()))
      .rejects.toThrow(/db did not answer within 1 s\..*It could not start: spawn hh-no-such-program ENOENT\./);
  });

  /* #2230: a node in a container made anew gets the id of the node before it, whose lock stays in the machine's folder. */
  it('starts a service whose start lock names its own id, left by the node before it', async () => {
    const m = await ranBefore();
    writeFileSync(join(m.home, 'supervisor'), String(process.pid));
    expect((await m.run())?.env.FAKE_PIECE).toMatch(/^hh_/);
    expect(m.lines('starts')).toHaveLength(2);
  });

  it.skipIf(noProc)('starts a service whose start lock names an id another process has since taken', async () => {
    const m = await ranBefore(), other = otherProcess();
    writeFileSync(join(m.home, 'supervisor'), `${other} 1`);
    expect((await m.run())?.env.FAKE_PIECE).toMatch(/^hh_/);
    expect(m.lines('starts')).toHaveLength(2);
  });

  const locks: [string, (pid: number) => string][] = [['an id alone, as a node before this one writes it', pid => String(pid)]];
  if (!noProc) locks.push(['its id and birth', pid => `${pid} ${born(pid)}`]);
  it.each(locks)('leaves the start to a live process whose lock holds %s, and names it', async (_what, written) => {
    const m = await ranBefore(500), other = otherProcess(), lock = join(m.home, 'supervisor');
    writeFileSync(lock, written(other));
    await expect(m.run()).rejects.toThrow(new RegExp(`db did not answer within 0\\.5 s\\..*Process ${other} holds its start`));
    expect(m.lines('starts')).toHaveLength(1);
    expect(readFileSync(lock, 'utf8')).toBe(written(other));
  });

  it('waits for a live process that holds a build, and builds what a lock of its own id left unbuilt', async () => {
    const m = await ranBefore(), builds = join(m.home, 'builds');
    const done = readdirSync(builds).find(name => name.endsWith('.done'))!, lock = join(builds, done.replace(/done$/, 'lock'));
    rmSync(join(builds, done));
    const other = otherProcess();
    writeFileSync(lock, String(other));
    /* The run looks for the build twice only once the live holder's lock has turned it away. */
    const turnedAway = looked(join(builds, done), 2);
    const run = m.run();
    await turnedAway;
    expect(m.lines('builds')).toHaveLength(1);
    expect(readFileSync(lock, 'utf8')).toBe(String(other));
    /* The same lock under this node's own id is one an earlier node left: the waiting run takes it and builds. */
    writeFileSync(lock, String(process.pid));
    expect((await run)?.env.FAKE_PIECE).toMatch(/^hh_/);
    expect(m.lines('builds')).toHaveLength(2);
  });

  it('sweeps the piece of a run whose node was killed, and keeps live pieces and what is not its own', async () => {
    const repo = repository(), m = machine();
    const live = await m.warm.pieceFor(repo.server, [...VITEST], 'lease-live', signal());
    /* Another node on the machine makes a piece and is killed before its run ends. */
    const other = spawn(process.execPath, ['--import', 'tsx', OWNER, m.root, repo.server], { stdio: ['ignore', 'pipe', 'inherit'] });
    let said = '';
    other.stdout.on('data', chunk => { said += String(chunk); });
    await eventually(() => /^hh_[0-9a-f]{12}\n/.test(said));
    const orphan = said.trim();
    expect(m.pieces()).toContain(orphan);
    other.kill('SIGKILL');
    await new Promise(resolve => other.once('exit', resolve));

    expect(await m.warm.sweep()).toBe(1);
    expect(m.pieces()).toEqual([live!.env.FAKE_PIECE]);
    expect(m.lines('dropped')).toEqual([orphan]);
  });

  it.skipIf(noProc)('sweeps the piece of an owner whose id another process has since taken', async () => {
    const repo = repository(), m = machine();
    const piece = await m.warm.pieceFor(repo.server, [...VITEST], 'lease-1', signal());
    const record = join(dirname(m.state()), 'owners', piece!.env.FAKE_PIECE!), other = otherProcess();
    writeFileSync(record, JSON.stringify({ pid: other, born: born(other), owner: 'lease-1' }));
    expect(await m.warm.sweep()).toBe(0);
    writeFileSync(record, JSON.stringify({ pid: other, born: '1', owner: 'lease-1' }));
    expect(await m.warm.sweep()).toBe(1);
    expect(m.pieces()).toEqual([]);
  });

  it('sweeps on start what a node before it left on the machine', async () => {
    const repo = repository(), m = machine();
    await m.warm.pieceFor(repo.server, [...VITEST], 'lease-1', signal());
    await m.warm.close({ stopServices: false });
    const again = new WarmServices({ root: m.root, user: null, sweepMs: 0 });
    cleanups.push(() => again.close({ stopServices: true }));
    await again.start();
    expect(m.pieces()).toEqual([]);
  });

  it('sweeps on a timer a piece its own run could not drop', async () => {
    const repo = repository(), m = machine({ sweepMs: 50 });
    await m.warm.start();
    const piece = await m.warm.pieceFor(repo.server, [...VITEST], 'lease-1', signal());
    writeFileSync(join(m.state(), 'drop-fails'), '');
    await expect(piece!.drop()).rejects.toThrow(/could not be dropped/);
    expect(m.pieces()).toEqual([piece!.env.FAKE_PIECE]);
    rmSync(join(m.state(), 'drop-fails'));
    await eventually(() => m.lines('dropped').includes(piece!.env.FAKE_PIECE));
    expect(m.pieces()).toEqual([]);
  });
});

/* #2322: what was left of #2242. A node that leaves waits for its sweep; a run's owner record is never seen half written;
   a service enters its folder as the agents' user; and the sweep's other ways. */
describe('the sweep of warm services, and where their commands run (#2322)', () => {
  /* A machine whose service is up with no piece, and its folder of the node's records. */
  async function swept() {
    const repo = repository(), m = machine();
    await (await m.warm.pieceFor(repo.server, [...VITEST], 'lease-0', signal()))!.drop();
    const home = dirname(m.state()), owners = join(home, 'owners');
    /* A piece of a run whose node is gone: its owner's process ended. */
    const orphan = async () => {
      const piece = (await m.warm.pieceFor(repo.server, [...VITEST], 'lease-gone', signal()))!.env.FAKE_PIECE!;
      writeFileSync(join(owners, piece), JSON.stringify({ pid: ended(), owner: 'lease-gone' }));
      return piece;
    };
    return { ...m, repo, home, owners, orphan };
  }

  it('waits, as it closes, for a sweep that is still going', async () => {
    const m = await swept();
    writeFileSync(join(m.state(), 'list-waits'), '');
    const order: string[] = [];
    const sweeping = m.warm.sweep().then(() => { order.push('swept'); });
    await until(() => existsSync(join(m.state(), 'listing')));
    const closing = m.warm.close({ stopServices: false }).then(() => { order.push('closed'); });
    /* Whatever close does not wait for is over by now. */
    await new Promise(resolve => setImmediate(resolve));
    writeFileSync(join(m.state(), 'list-go'), '');
    await Promise.all([sweeping, closing]);
    expect(order).toEqual(['swept', 'closed']);
  });

  it('sweeps no more once it closed, and leaves a piece whose owner is gone to the next node', async () => {
    const m = await swept();
    const piece = await m.orphan();
    await m.warm.close({ stopServices: false });
    expect(await m.warm.sweep()).toBe(0);
    expect([m.pieces(), readdirSync(m.owners)]).toEqual([[piece], [piece]]);
  });

  it("writes a run's owner record whole, so a sweep that reads it meanwhile never takes the run for gone", async () => {
    const m = await swept();
    const torn: string[] = [];
    let looked = 0;
    Object.assign(halves, { mark: 'lease-torn', between: () => {
      looked++;
      for (const name of readdirSync(m.owners)) {
        try { JSON.parse(readFileSync(join(m.owners, name), 'utf8')); } catch { torn.push(name); }
      }
    } });
    onTestFinished(() => { Object.assign(halves, { mark: '', between: () => {} }); });
    const piece = await m.warm.pieceFor(m.repo.server, [...VITEST], 'lease-torn', signal());
    expect(looked).toBeGreaterThan(0);
    expect(torn).toEqual([]);
    expect(await m.warm.sweep()).toBe(0);
    expect(m.pieces()).toEqual([piece!.env.FAKE_PIECE]);
    await piece!.drop();
  });

  it.skipIf(process.getuid?.() !== 0)("enters a command's folder as the agents' user, never as root first", async () => {
    const at = (command: { program: string; args: string[] }) => ({ ...command, cwd: 'locked' });
    const made = { program: process.execPath, args: ['-e', 'process.stdout.write(`FAKE_PIECE=${process.argv[1]}\\nFAKE_URL=x\\n`)', '{piece}'] };
    const none = { program: process.execPath, args: ['-e', ''] };
    const repo = repository(declaration({ start: undefined, ready: undefined, build: { inputs: ['apps/server/drizzle/**'], command: at(none) }, piece: { create: at(made), drop: at(none), list: at(none), env: ['FAKE_PIECE', 'FAKE_URL'] } }));
    chmodSync(repo.dir, 0o755);
    /* A folder of the repository only root may enter. */
    mkdirSync(join(repo.dir, 'locked'), { mode: 0o700 });
    const m = machine({ user: { uid: 1000, gid: 1000 } });
    const failed = await m.warm.pieceFor(repo.server, [...VITEST], 'lease-locked', signal()).then(() => null, (error: Error) => error.message);
    expect(failed, 'the build fails').toMatch(/could not be built/);
    /* For the folder, which the agents' user may not enter: not for anything else its command might fail on. */
    expect(failed).toMatch(/cd\b.*locked/);
  });

  it.skipIf(process.getuid?.() !== 0)("enters a folder whose name a shell would read as more than a name, as the agents' user", async () => {
    const odd = '-odd $HOME dir';
    const at = (command: { program: string; args: string[] }) => ({ ...command, cwd: odd });
    const made = { program: process.execPath, args: ['-e', 'process.stdout.write(`FAKE_PIECE=${process.argv[1]}\\nFAKE_URL=${process.cwd()} ${process.getuid()}\\n`)', '{piece}'] };
    const none = { program: process.execPath, args: ['-e', ''] };
    const repo = repository(declaration({ start: undefined, ready: undefined, build: { inputs: ['apps/server/drizzle/**'], command: at(none) }, piece: { create: at(made), drop: at(none), list: at(none), env: ['FAKE_PIECE', 'FAKE_URL'] } }));
    chmodSync(repo.dir, 0o755);
    mkdirSync(join(repo.dir, odd), { mode: 0o755 });
    const m = machine({ user: { uid: 1000, gid: 1000 } });
    const piece = await m.warm.pieceFor(repo.server, [...VITEST], 'lease-odd', signal());
    expect(piece!.env.FAKE_URL).toBe(`${join(repo.dir, odd)} 1000`);
    await piece!.drop();
  });

  it('forgets the record of a gone owner whose piece the service no longer lists, and keeps a live one', async () => {
    const m = await swept();
    const other = otherProcess();
    writeFileSync(join(m.owners, 'hh_00000000000a'), JSON.stringify({ pid: ended(), owner: 'lease-a' }));
    writeFileSync(join(m.owners, 'hh_00000000000b'), JSON.stringify({ pid: other, owner: 'lease-b' }));
    expect(await m.warm.sweep()).toBe(0);
    expect(readdirSync(m.owners)).toEqual(['hh_00000000000b']);
  });

  it('touches nothing of a service that cannot list its pieces', async () => {
    const m = await swept();
    const piece = await m.orphan();
    writeFileSync(join(m.state(), 'list-fails'), '');
    expect(await m.warm.sweep()).toBe(0);
    expect(m.pieces()).toEqual([piece]);
    expect(readdirSync(m.owners)).toEqual([piece]);
  });

  it("touches nothing of a service whose node's record cannot be read", async () => {
    const m = await swept();
    const piece = await m.orphan();
    writeFileSync(join(m.home, 'service.json'), '{');
    expect(await m.warm.sweep()).toBe(0);
    expect(m.pieces()).toEqual([piece]);
  });

  it('drops a piece whose owner records are gone, folder and all', async () => {
    const m = await swept();
    const piece = await m.orphan();
    rmSync(m.owners, { recursive: true });
    expect(await m.warm.sweep()).toBe(1);
    expect(m.lines('dropped')).toContain(piece);
    expect(existsSync(m.owners)).toBe(false);
  });

  it('keeps a piece it could not drop, and its record, for the next sweep', async () => {
    const m = await swept();
    const piece = await m.orphan();
    writeFileSync(join(m.state(), 'drop-fails'), '');
    expect(await m.warm.sweep()).toBe(0);
    expect([m.pieces(), readdirSync(m.owners)]).toEqual([[piece], [piece]]);
    rmSync(join(m.state(), 'drop-fails'));
    expect(await m.warm.sweep()).toBe(1);
    expect([m.pieces(), readdirSync(m.owners)]).toEqual([[], []]);
  });
});

/* #2242: a repository's files are its agents', who can put a link, a pipe or a device anywhere in them, and the node may run as
   root: it reads none of them itself, follows no link and reads only plain files of a bounded size. */
describe('the files of a repository a check runs in (#2242)', () => {
  /* A folder of the machine no repository holds. */
  function elsewhere(): string {
    const dir = mkdtempSync(join(tmpdir(), 'hh-warm-elsewhere-'));
    cleanups.push(() => rmSync(dir, { recursive: true, force: true }));
    return dir;
  }
  const ask = (m: ReturnType<typeof machine>, repo: ReturnType<typeof repository>, lease = 'lease-1') =>
    m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], lease, signal());

  const declarations: [string, (file: string) => void, RegExp][] = [
    ['a link to a file elsewhere', file => { const to = join(elsewhere(), 'declared.json'); renameSync(file, to); symlinkSync(to, file); }, /is a link/],
    ['in a folder that is a link', file => { const to = join(elsewhere(), 'hornhoof'); renameSync(dirname(file), to); symlinkSync(to, dirname(file)); }, /is a link/],
    ['larger than a declaration can be', file => { writeFileSync(file, `${readFileSync(file, 'utf8')}${' '.repeat(300 * 1024)}`); }, /is larger than \d+ bytes/],
    ['a pipe, which it does not wait on', file => { rmSync(file); execFileSync('mkfifo', [file]); }, /is not a plain file/],
  ];
  it.each(declarations)('reads no declaration that is %s', async (_what, spoil, why) => {
    const repo = repository(), m = machine();
    spoil(join(repo.dir, WARM_SERVICES));
    await expect(ask(m, repo)).rejects.toThrow(why);
    expect(readdirSync(m.root)).toEqual([]);
  });

  it('builds from no file behind a link of the repository', async () => {
    const repo = repository(), m = machine(), other = elsewhere(), inputs = join(repo.dir, 'apps/server/drizzle');
    rmSync(inputs, { recursive: true });
    writeFileSync(join(other, '0001.sql'), 'secret one\n');
    symlinkSync(other, inputs);
    await (await ask(m, repo))!.drop();
    writeFileSync(join(other, '0001.sql'), 'secret two\n');
    await (await ask(m, repo, 'lease-2'))!.drop();
    expect(m.lines('builds')).toHaveLength(1);
  });

  it('builds from no input larger than the node reads', async () => {
    const repo = repository(), m = machine(), large = join(repo.dir, 'apps/server/drizzle/large.sql');
    writeFileSync(large, '');
    truncateSync(large, 65 * 1024 * 1024);
    await expect(ask(m, repo)).rejects.toThrow(/large\.sql is larger than \d+ bytes/);
    expect(m.pieces()).toEqual([]);
  });

  it('reads a repository only through the files its agents\' user reads for it', async () => {
    const files = repositoryFiles(null), asked: string[] = [];
    const repo = repository(), m = machine({ files: {
      ...files,
      readWithin: (path, under, max) => { asked.push(`read ${path.slice(under.length + 1)}`); return files.readWithin(path, under, max); },
      digests: (paths, under, max) => { asked.push(...paths.map(path => `digest ${path.slice(under.length + 1)}`)); return files.digests(paths, under, max); },
    } });
    await (await ask(m, repo))!.drop();
    expect(asked).toEqual([`read ${WARM_SERVICES}`, 'digest apps/server/drizzle/0001.sql']);
  });
});

describe("warm services and the agents' user (#2242)", () => {
  const ask = (m: ReturnType<typeof machine>, repo: ReturnType<typeof repository>, stop = new AbortController()) =>
    m.warm.pieceFor(repo.server, [...VITEST, 'test/a.test.ts'], 'lease-user', stop.signal);

  /* A service kept on the machine as a node before this one left it: its list writes to marker when it runs. */
  function kept(root: string, uid: number, repo: string, marker: string) {
    const [service] = declaration({ piece: { ...declaration().services[0]!.piece, list: { program: process.execPath, args: ['-e', `require('fs').appendFileSync(${JSON.stringify(marker)}, 'ran')`], cwd: '.' } } }).services;
    const home = join(root, `db-000000000000-${uid}`);
    mkdirSync(join(home, 'owners'), { recursive: true });
    writeFileSync(join(home, 'service.json'), JSON.stringify({ service, repository: repo }));
  }

  it("runs nothing a repository declares, nor what an earlier node kept, on a node that runs as root with no agents' user", async () => {
    const repo = repository(), m = machine(), marker = join(repo.dir, 'marker');
    kept(m.root, 0, repo.dir, marker);
    const root = vi.spyOn(process, 'getuid').mockReturnValue(0);
    try {
      expect(await m.warm.sweep()).toBe(0);
      await m.warm.start();
      await expect(ask(m, repo)).rejects.toThrow(/need the agents' user on a node that runs as root/);
    } finally { root.mockRestore(); }
    expect(existsSync(marker)).toBe(false);
    expect(readdirSync(m.root)).toEqual(['db-000000000000-0']);
  });

  it('sweeps only the services kept for the user it runs their commands as', async () => {
    const repo = repository(), m = machine(), marker = join(repo.dir, 'marker');
    kept(m.root, process.getuid!() + 1, repo.dir, marker);
    expect(await m.warm.sweep()).toBe(0);
    expect(existsSync(marker)).toBe(false);
  });

  it('reads the repository with the run, and lets the run go at once when it stops waiting on it', async () => {
    const files = repositoryFiles(null), seen: (AbortSignal | undefined)[] = [];
    cleanups.push(() => files.stop());
    let reached = () => {};
    const atDigests = new Promise<void>(done => { reached = () => done(); });
    const repo = repository(), m = machine({ files: {
      ...files,
      entry: (path, signal) => { seen.push(signal); return files.entry(path, signal); },
      files: (path, under, max, signal) => { seen.push(signal); return files.files(path, under, max, signal); },
      readWithin: (path, under, max, signal) => { seen.push(signal); return files.readWithin(path, under, max, signal); },
      /* As a helper the agents stopped: it answers nothing until the run lets it go. */
      digests: (_paths, _under, _max, _budget, signal) => {
        seen.push(signal); reached();
        return new Promise<string[]>((_done, fail) => { signal?.addEventListener('abort', () => fail(signal.reason), { once: true }); });
      },
    } });
    const stop = new AbortController(), asked = ask(m, repo, stop);
    await atDigests;
    expect(seen.length).toBeGreaterThan(3);
    expect(seen.every(signal => signal === stop.signal)).toBe(true);
    stop.abort(new Error('the check ended'));
    await expect(asked).rejects.toThrow(/the check ended/);
    expect(m.pieces()).toEqual([]);
  });
});
