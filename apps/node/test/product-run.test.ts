import { execFileSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { rmSync } from 'node:fs';
import { access, mkdtemp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { afterEach, describe, expect, it, onTestFinished, vi } from 'vitest';
const sharedState = vi.hoisted(() => ({ builderFiles: new Set<string>(), jobUid: 2_000_000_000 + (process.getuid?.() ?? 0) % 1_000_000, builderUid: 2_001_000_000 + (process.getuid?.() ?? 0) % 1_000_000 }));
import type { TestEnvironmentV1, TestService, ServerMessage } from '@hornhoof/protocol';
/* Programs a user leaves running, in the part's own /proc (#2459): a command run as a user leaves one, and no folder may be
   handed to a user while a program of theirs runs. */
const programs = vi.hoisted(() => ({ proc: null as string | null, pids: new Map<number, number>(), handed: [] as string[], handedWhileRunning: [] as string[] }));
// Only the unavailable OS identity operations are doubled. Git, files, cache, commands and cleanup are real.
vi.mock('node:child_process', async original => {
  const module = await original<typeof import('node:child_process')>();
  const { mkdirSync, writeFileSync } = await vi.importActual<typeof import('node:fs')>('node:fs');
  const leave = (uid: number) => {
    const pid = programs.pids.get(uid);
    if (!programs.proc || pid === undefined) return;
    mkdirSync(`${programs.proc}/${pid}`, { recursive: true });
    writeFileSync(`${programs.proc}/${pid}/status`, `State: S (sleeping)\nUid:\t${uid}\t${uid}\t${uid}\t${uid}\n`);
  };
  return { ...module, spawn: (bin: string, args: string[], options: import('node:child_process').SpawnOptions) => {
    if (options.uid !== undefined) leave(options.uid);
    const child = module.spawn(bin, args, { ...options, uid: undefined, gid: undefined });
    if (child.send) {
      const originalSend = child.send;
      vi.spyOn(child, 'send').mockImplementation((message, ...rest) => Reflect.apply(originalSend, child, [typeof message === 'object' && message !== null && 'uid' in message ? { ...message, uid: process.getuid?.(), gid: process.getgid?.() } : message, ...rest]) as boolean);
    }
    return child;
  } };
});
vi.mock('node:fs', async original => {
  const module = await original<typeof import('node:fs')>();
  const reportFiles = new Set<number>();
  return { ...module, chownSync: () => {}, fchownSync: () => {},
    openSync: (path: import('node:fs').PathLike, flags: string | number, mode?: import('node:fs').Mode) => {
      const fd = module.openSync(path, flags, mode);
      if (String(path).includes('/reports/')) reportFiles.add(fd);
      return fd;
    },
    closeSync: (fd: number) => { reportFiles.delete(fd); module.closeSync(fd); },
    fstatSync: (fd: number) => { const stat = module.fstatSync(fd); return reportFiles.has(fd) && stat.uid === process.getuid?.() ? Object.assign(stat, { uid: sharedState.jobUid }) : stat; },
    /* The shared folders hold only what the builder left there; the node reads them a few names at a time (Security #2457). */
    opendirSync: (path: import('node:fs').PathLike, options?: import('node:fs').OpenDirOptions) => {
      const folder = String(path);
      if (!['/tmp', '/var/tmp', '/dev/shm'].includes(folder)) return module.opendirSync(path, options);
      const names = [...sharedState.builderFiles].filter(file => file.startsWith(folder + '/') && !file.slice(folder.length + 1).includes('/')).map(file => file.slice(folder.length + 1));
      const as = (name: string) => (options?.encoding === 'latin1' ? Buffer.from(name).toString('latin1') : name);
      return { readSync: () => { const name = names.shift(); return name === undefined ? null : { name: as(name) }; }, closeSync: () => {} } as unknown as import('node:fs').Dir;
    },
    lstatSync: (path: import('node:fs').PathLike) => { const stat = module.lstatSync(path); return sharedState.builderFiles.has(String(path)) ? Object.assign(stat, { uid: sharedState.builderUid }) : stat; },
  };
});
vi.mock('node:fs/promises', async original => ({ ...await original<typeof import('node:fs/promises')>(), chown: async () => {} }));
vi.mock('../src/isolation.js', async original => {
  const module = await original<typeof import('../src/isolation.js')>();
  const { existsSync } = await vi.importActual<typeof import('node:fs')>('node:fs');
  const handTo = (path: string, uid: number) => {
    const pid = programs.pids.get(uid);
    if (!programs.proc || pid === undefined) return;
    programs.handed.push(path);
    if (existsSync(`${programs.proc}/${pid}`)) programs.handedWhileRunning.push(path);
  };
  return { ...module, userFor: () => ({ uid: sharedState.builderUid, gid: sharedState.builderUid }), ensurePasswd: () => {}, prepareFolder: (path: string, user: { uid: number } | null) => {
    if (user) handTo(path, user.uid);
    return module.prepareFolder(path, null);
  } };
});
import { describeTestEnvironment, readTestEnvironment } from '../src/test-environment.js';
import { HIDDEN } from '../src/redact.js';
import { runTests, syncHarness } from '../src/tests.js';
import { eventually } from '../../../test-support/eventually.mjs';
const roots: string[] = [];
/* Times that never run out: the longest a timer waits, and a part's, whose output may still take a minute past it. */
const NEVER_MS = 2_147_483_647, NEVER_PART_MS = NEVER_MS - 60_000;
/* A clock that moves only when the test moves it, for the part's timers, its time and the waits that end at a moment, which
   Node's own AbortSignal.timeout would keep on the real clock. */
function fakeClock(): void {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
  vi.spyOn(AbortSignal, 'timeout').mockImplementation(ms => {
    const timer = new AbortController();
    setTimeout(() => { timer.abort(new DOMException('The operation timed out.', 'TimeoutError')); }, ms);
    return timer.signal;
  });
  onTestFinished(() => { vi.restoreAllMocks(); vi.useRealTimers(); });
}
/* Runs a part into its time limit: the clock moves only once the part's command is up, to just short of the limit and then
   to it. */
async function ranOut<T>(run: () => Promise<T>, started: string, limitMs: number): Promise<T> {
  fakeClock();
  let ended = false;
  const running = run().finally(() => { ended = true; });
  await eventually(async () => await readFile(started).catch(() => null) !== null);
  await vi.advanceTimersByTimeAsync(limitMs - 1);
  expect(ended).toBe(false);
  await vi.advanceTimersByTimeAsync(1);
  return running;
}
afterEach(async () => { for (const root of roots.splice(0)) await rm(root, { recursive: true, force: true }); });
const command = (code: string) => ({ program: 'node', args: ['-e', code], cwd: '.' });
async function fixture(configure?: (manifest: TestEnvironmentV1) => void, files: Record<string, string> = {}) {
  const root = await mkdtemp(join(tmpdir(), 'hh-product-contract-')); roots.push(root);
  const source = join(root, 'source'); await mkdir(join(source, '.hornhoof'), { recursive: true }); await mkdir(join(root, 'proc'));
  const manifest: TestEnvironmentV1 = { version: 1, defaultProfile: 'fast', profiles: [{ id: 'fast', requiredSuiteIds: ['unit'] }], runtimes: [{ id: 'node', version: process.versions.node.split('.')[0] }],
    dependencies: { adapter: 'npm', inputs: ['package-lock.json'], install: [command("const f=require('fs');f.mkdirSync('node_modules');f.writeFileSync('node_modules/ready','dep')")], paths: ['node_modules'], cache: 'copy' },
    services: [], prepare: [{ id: 'schema', profiles: ['fast'], serviceIds: [], inputs: ['migration.sql'], commands: [command("const f=require('fs');f.mkdirSync('template');f.writeFileSync('template/ready',f.readFileSync('migration.sql'))")], artifacts: [{ path: 'template', format: 'directory', env: 'HH_TEMPLATE' }] }], reset: null,
    suites: [{ id: 'unit', root: '.', files: ['test.js'], run: { program: 'node', args: ['test.js'], cwd: '.' }, split: { kind: 'argv-files' }, profiles: ['fast'] }], impact: { adapter: 'whole-package', fullPackageGlobs: [], migrationCheck: { status: 'unsupported', reason: 'No rollback.' } }, mutation: { status: 'unsupported', language: 'javascript', reason: 'Not configured.' } };
  configure?.(manifest);
  await writeFile(join(source, '.hornhoof/test-environment.json'), JSON.stringify(manifest)); await writeFile(join(source, 'package-lock.json'), '{"lockfileVersion":3}'); await writeFile(join(source, 'migration.sql'), 'schema ready');
  await writeFile(join(source, 'test.js'), "const f=require('fs');if(f.readFileSync(process.env.HH_TEMPLATE+'/ready','utf8')!=='schema ready'||f.readFileSync('node_modules/ready','utf8')!=='dep')process.exit(7);console.log('product ready',JSON.stringify(process.argv.slice(2))); ");
  for (const [file, contents] of Object.entries(files)) await writeFile(join(source, file), contents);
  const git = (...args: string[]) => execFileSync('git', args, { cwd: source, env: { ...process.env, GIT_AUTHOR_NAME: 'Fixture', GIT_AUTHOR_EMAIL: 'fixture@example.test', GIT_COMMITTER_NAME: 'Fixture', GIT_COMMITTER_EMAIL: 'fixture@example.test' }, encoding: 'utf8' }).trim();
  git('init', '-q'); git('add', '.'); git('commit', '-qm', 'Product fixture');
  const commitSha = git('rev-parse', 'HEAD'), repo = { url: pathToFileURL(source).href, token: '' };
  const repositoryScope = { companyId: '11111111-1111-4111-8111-111111111111', repositoryOwnerId: '22222222-2222-4222-8222-222222222222', repoUrlHash: createHash('sha256').update(repo.url).digest('hex') }, dir = join(root, 'node');
  const description = await readTestEnvironment(repo, repositoryScope, commitSha, { cacheRoot: join(dir, 'cache'), deadline: Date.now() + NEVER_MS, signal: new AbortController().signal, log: () => {} });
  const msg: Extract<ServerMessage, { type: 'tests.run' }> = { type: 'tests.run', partId: 'part-one', repo, repositoryScope, commitSha, branch: null, task: 1, command: '', part: 1, parts: 1, timeoutMs: NEVER_PART_MS, environment: { snapshot: { description, profile: 'fast' }, selection: { kind: 'suite', suiteId: 'unit', files: ['test.js'] } } };
  return { root, source, dir, msg };
}
it('executes cold then warm pinned product commands and returns validated cache/phase evidence', async () => {
  const f = await fixture(), options = { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} };
  const cold = await runTests(f.msg, options);
  expect(cold).toMatchObject({ ok: true, commit: f.msg.commitSha, environmentReceipt: { dependencies: { hit: false }, environments: [{ unitId: 'schema', hit: false }] } }); expect(cold.log).toContain('product ready ["./test.js"]');
  const warm = await runTests({ ...f.msg, partId: 'part-two' }, options);
  expect(warm).toMatchObject({ ok: true, environmentReceipt: { dependencies: { hit: true }, environments: [{ hit: true }], files: ['test.js'] } });
  expect(Object.values(warm.environmentReceipt!.phases).every(value => value >= 0)).toBe(true);
  await expect(readFile(join(f.dir, 'runs', 'part-two', 'repo', 'test.js'))).rejects.toThrow();
});
it('refuses product execution without a distinct isolated job user and rejects forged pinned evidence', async () => {
  const f = await fixture();
  const refused = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: null, hidden: [] }); expect(refused.ok).toBe(false); expect(refused.log).toContain('isolation_missing');
  f.msg.environment!.snapshot.description.manifestHash = 'f'.repeat(64);
  const forged = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} });
  expect(forged.ok).toBe(false); expect(forged.log).toContain('description_mismatch');
});

it('rejects stale tracked input evidence at the same SHA before running a product command', async () => {
  const f = await fixture(); f.msg.environment!.snapshot.description.inputDigests[0].digest = 'f'.repeat(64);
  const result = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} });
  expect(result).toMatchObject({ ok: false, commit: null }); expect(result.log).toContain('description_mismatch'); expect(result.log).not.toContain('product ready');
});

it('integrates the real process service provider with cached stopped state and private per-part copies', async () => {
  const f = await fixture(manifest => {
    manifest.dependencies.install = []; manifest.dependencies.paths = []; manifest.dependencies.inputs = [];
    manifest.services = [fixtureService()];
    manifest.prepare = [{ id: 'state', profiles: ['fast'], serviceIds: ['fixture'], inputs: [], commands: [command("require('fs').writeFileSync(process.env.HH_SERVICE_STATE+'/data/db','prepared')")], artifacts: [{ service: 'fixture', path: '.' }] }];
    manifest.suites[0].run = command("const f=require('fs'),p=require('path'),s=process.env.HH_SERVICE_STATE;if((f.statSync(p.resolve(s,'../../..')).mode&511)!==493)throw Error('service parent must be traversable');if(f.readFileSync(s+'/data/db','utf8')!=='prepared')process.exit(7);f.writeFileSync(s+'/data/db','consumer mutation');console.log('provider ready')");
  });
  const options = { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} };
  const first = await runTests(f.msg, options);
  expect(first, first.log + JSON.stringify(first.environmentReceipt?.phases)).toMatchObject({ ok: true, environmentReceipt: { environments: [{ unitId: 'state', hit: false }] } }); expect(first.log).toContain('provider ready');
  const warm = await runTests({ ...f.msg, partId: 'part-two' }, options);
  expect(warm).toMatchObject({ ok: true, environmentReceipt: { environments: [{ unitId: 'state', hit: true }] } }); expect(warm.log).toContain('provider ready');
});

function fixtureService(): TestService { return { id: 'fixture', runtime: 'node', profiles: ['fast'], driver: 'process', options: {
      start: command("const f=require('fs'),p=require('path'),s=process.env.HH_SERVICE_STATE;if(!f.existsSync(p.join(s,'data/db')))f.writeFileSync(p.join(s,'data/db'),'fresh');f.writeFileSync(p.join(s,'running'),'yes');process.on('SIGINT',()=>{f.rmSync(p.join(s,'running'),{force:true});process.exit(0)});setInterval(()=>{},100)"),
      /* It looks for the running service until it is up, with no limit of its own: the part's time is the limit. */
      readiness: command("const f=require('fs'),p=require('path'),s=process.env.HH_SERVICE_STATE;const t=setInterval(()=>{if(f.existsSync(p.join(s,'running'))){clearInterval(t);process.exit(0)}},10)"),
      /* The longest stop a manifest may give, longer than the runner gives a whole test, so it never runs out in one: the
         service stops at once. */
      stop: { signal: 'SIGINT', graceMs: 30_000 }, statePaths: ['data'],
    } }; }

it('opens a described service with fresh state when no preparation unit declares its template', async () => {
  const f = await fixture(manifest => {
    manifest.dependencies.install = []; manifest.dependencies.paths = []; manifest.dependencies.inputs = [];
    manifest.services = [fixtureService()]; manifest.prepare = [];
    manifest.suites[0].run = command("const f=require('fs');if(f.readFileSync(process.env.HH_SERVICE_STATE+'/data/db','utf8')!=='fresh')process.exit(7);console.log('fresh service')");
  });
  const result = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} });
  expect(result, result.log).toMatchObject({ ok: true, environmentReceipt: { environments: [] } }); expect(result.log).toContain('fresh service');
});

it('runs a part reset and passes a JSON file selection literally', async () => {
  const f = await fixture(manifest => {
    manifest.reset = [{ suiteIds: ['unit'], scope: 'part', inputs: [], command: command("require('fs').writeFileSync('reset-ready','yes')") }];
    manifest.suites[0].split = { kind: 'json-file' };
    manifest.suites[0].run = command("const f=require('fs');if(f.readFileSync('reset-ready','utf8')!=='yes')process.exit(7);console.log('json selection',f.readFileSync(process.env.HH_TEST_FILES,'utf8'))");
  });
  const result = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} });
  expect(result, result.log).toMatchObject({ ok: true }); expect(result.log).toContain('json selection ["./test.js"]');
});
it('executes its final leaf commands once without suite file arguments', async () => {
  const f = await fixture(manifest => { manifest.suites[0].finalChecks = [command("console.log('final leaf',JSON.stringify(process.argv.slice(1)))")]; });
  f.msg.environment!.selection = { kind: 'final', suiteId: 'unit', files: [] };
  const result = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} });
  expect(result, result.log).toMatchObject({ ok: true, environmentReceipt: { kind: 'final', files: [] } });
  expect(result.log.match(/final leaf \[\]/g)).toHaveLength(1);
});
async function commandOnlyFixture(code: string) {
  return fixture(manifest => { manifest.dependencies.install = []; manifest.dependencies.paths = []; manifest.dependencies.inputs = []; manifest.prepare = []; manifest.suites[0].run = command(code); });
}
it('reports a failing literal product command and still removes its attempt', async () => {
  const f = await commandOnlyFixture('process.exit(7)');
  const result = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} });
  expect(result).toMatchObject({ ok: false, error: 'failed', exitCode: 7 }); expect(result.log).toContain('exit 7');
});
it('retains cleanup through caller cancellation of a running product command', async () => {
  const f = await commandOnlyFixture("require('fs').writeFileSync('started','yes');setInterval(()=>{},100)"), stop = new AbortController();
  const result = runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], signal: stop.signal, prepareRepoBrowser: async () => {} });
  const started = join(f.dir, 'runs', f.msg.partId, 'repo', 'started');
  await eventually(async () => await readFile(started).catch(() => null) !== null);
  stop.abort(new Error('Caller cancelled'));
  expect(await result).toMatchObject({ ok: false, error: 'cancelled' }); await expect(readFile(started)).rejects.toThrow();
});
it('reports an execution timeout after reaching a product command and finishing cleanup', async () => {
  const f = await commandOnlyFixture("require('fs').writeFileSync('reached','yes');console.log('command reached');setInterval(()=>{},100)"); f.msg.timeoutMs = 5000;
  const result = await ranOut(() => runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} }), join(f.dir, 'runs', f.msg.partId, 'repo', 'reached'), 5000);
  expect(result).toMatchObject({ ok: false, error: 'timeout' }); expect(result.log).toContain('command reached');
});


it.each([false, true])('sweeps builder shared state after preparation failure=%s', async fail => {
  const shared = join('/tmp', `hh399-builder-${randomUUID()}`); sharedState.builderFiles.add(shared);
  try {
    const f = await fixture(manifest => { manifest.dependencies.install = [command(`require('fs').writeFileSync(${JSON.stringify(shared)}, 'undeclared builder state');${fail ? 'process.exit(9)' : "require('fs').mkdirSync('node_modules');require('fs').writeFileSync('node_modules/ready','dep')"}`)]; });
    /* What the builder left goes with the builder's rights (#2428); only taking them, which a test cannot, is doubled. */
    const removedAs: { path: string; uid: number }[] = [];
    const remove = async (path: string, as: { uid: number }) => { removedAs.push({ path, uid: as.uid }); await rm(path, { recursive: true, force: true }); return true; };
    const result = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {}, runs: { remove } });
    expect(result.ok).toBe(!fail);
    await expect(readFile(shared)).rejects.toThrow();
    expect(removedAs).toContainEqual({ path: shared, uid: sharedState.builderUid });
  } finally { sharedState.builderFiles.delete(shared); await rm(shared, { force: true }); }
});

/* The node's own log hides what the company keeps secret, as a run's output does (#2428): here a secret names the remnant. */
it('logs shared-folder retention reasons when syncHarness cannot remove builder remnants', async () => {
  const secret = randomUUID(), shared = join('/tmp', `hh2428-sync-${secret}`); sharedState.builderFiles.add(shared);
  try {
    const f = await fixture(manifest => { manifest.dependencies.install = [command(`require('fs').writeFileSync(${JSON.stringify(shared)}, 'sync remnant');require('fs').mkdirSync('node_modules');require('fs').writeFileSync('node_modules/ready','dep')`)]; });
    const logged: string[] = [];
    const synced = await syncHarness(
      { type: 'tests.harness', requestId: 'req-2428', repo: f.msg.repo!, repositoryScope: f.msg.repositoryScope!, commitSha: f.msg.commitSha! },
      { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [secret], prepareRepoBrowser: async () => {}, runs: { remove: async () => false }, log: line => logged.push(line) },
    );
    expect(synced.result.status).toBe('ready');
    expect(logged.some(line => line.includes('What the run left in the shared folders could not all be removed:') && line.includes(join('/tmp', `hh2428-sync-${HIDDEN}`)))).toBe(true);
    expect(logged.filter(line => line.includes(secret))).toEqual([]);
  } finally { sharedState.builderFiles.delete(shared); await rm(shared, { force: true }); }
});

/* Root changes the owner of what is in a folder it hands to a user, so a program of theirs that runs meanwhile could swap an entry
   for a link (Security #2459): each handover comes once no program of that user runs, though their commands leave programs. */
it('hands a part, its builder and a harness sync their folders only while no program of their user runs (#2459)', async () => {
  const kill = process.kill.bind(process);
  vi.spyOn(process, 'kill').mockImplementation((pid, signal) => {
    if (![...programs.pids.values()].includes(pid)) return kill(pid, signal);
    rmSync(join(programs.proc!, String(pid)), { recursive: true, force: true });
    return true;
  });
  onTestFinished(() => { vi.restoreAllMocks(); programs.proc = null; programs.pids.clear(); programs.handed.length = 0; programs.handedWhileRunning.length = 0; });
  const f = await fixture(), proc = join(f.root, 'proc'), options = { dir: f.dir, proc, user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} };
  programs.proc = proc; programs.pids.set(sharedState.jobUid, 2_147_483_645).set(sharedState.builderUid, 2_147_483_644);
  const leftBefore = async () => { for (const [uid, pid] of programs.pids) { await mkdir(join(proc, String(pid))); await writeFile(join(proc, String(pid), 'status'), `State: S (sleeping)\nUid:\t${uid}\t${uid}\t${uid}\t${uid}\n`); } };
  await leftBefore();
  expect((await runTests(f.msg, options)).ok).toBe(true);
  await leftBefore();
  expect((await syncHarness({ type: 'tests.harness', requestId: 'req-2459', repo: f.msg.repo!, repositoryScope: f.msg.repositoryScope!, commitSha: f.msg.commitSha! }, { ...options, dir: join(f.root, 'synced') })).result.status).toBe('ready');
  const part = join(f.dir, 'runs', f.msg.partId);
  expect(programs.handed).toEqual(expect.arrayContaining([join(part, 'home'), join(part, 'tmp'), join(part, 'reports'), join(part, 'repo')]));
  expect(programs.handed.some(path => /\/builders\/unit-[^/]+$/.test(path))).toBe(true);
  expect(programs.handed).toContain(join(f.root, 'synced', 'runs', 'harness-req-2459', 'repo'));
  expect(programs.handedWhileRunning).toEqual([]);
});

it('does not return a manual part until its disposable UID has quiesced', async () => {
  const f = await fixture(), processDir = join(f.root, 'proc', '2147483647'); await mkdir(processDir);
  await writeFile(join(processDir, 'status'), `State: S (sleeping)\nUid: ${sharedState.jobUid} ${sharedState.jobUid} ${sharedState.jobUid} ${sharedState.jobUid}\n`);
  let killed!: () => void, finished = false; const stopping = new Promise<void>(resolve => { killed = resolve; });
  const kill = process.kill.bind(process), spy = vi.spyOn(process, 'kill').mockImplementation((pid, signal) => { if (pid === 2147483647) { killed(); return true; } return kill(pid, signal); });
  const running = runTests({ ...f.msg, environment: undefined, repo: null, kind: 'work', command: 'true' }, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [] }).then(result => { finished = true; return result; });
  try {
    await stopping; await new Promise<void>(resolve => setImmediate(resolve));
    expect(finished).toBe(false);
  } finally { await rm(processDir, { recursive: true }); await running; spy.mockRestore(); }
  expect((await running).ok).toBe(true);
});

async function batchFixture(codes: string[], prepare = false) {
  const files = codes.map((_, index) => index === 0 ? 'test.js' : `test-${index}.js`);
  const f = await fixture(manifest => {
    manifest.dependencies = { adapter: 'none', inputs: [], install: [], paths: [], cache: 'none' }; manifest.prepare = [];
    manifest.suites = codes.map((code, index) => ({ id: `suite-${index}`, root: '.', files: [files[index]!], run: command(code), split: { kind: 'argv-files' }, profiles: ['fast'] }));
    manifest.profiles[0]!.requiredSuiteIds = manifest.suites.map(suite => suite.id);
    manifest.execution = { version: 2, ...(prepare ? { oncePreparation: { profiles: ['fast'], suiteIds: ['suite-0'], commands: [command("console.log('once static command')")] } } : {}) };
  }, Object.fromEntries(files.slice(1).map(file => [file, '// canonical tracked input'])));
  f.msg.environment!.selection = prepare ? { kind: 'prepare', version: 2, expectedCommitSha: f.msg.commitSha! } : {
    kind: 'batch', version: 2, expectedCommitSha: f.msg.commitSha!, selections: files.map((file, index) => ({ kind: 'suite', suiteId: `suite-${index}`, files: [file], shard: { index: 1, count: 1 } })),
  };
  return { ...f, options: { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} } };
}
describe('versioned node execution', () => {
  it('executes every suite and returns every successful outcome in order', async () => {
    const f = await batchFixture(["console.log('first batch member')", "console.log('second batch member')"]);
    const result = await runTests(f.msg, f.options);
    expect(result, result.log).toMatchObject({ ok: true, commit: f.msg.commitSha, environmentReceipt: { version: 2, profile: 'fast', selection: f.msg.environment!.selection,
      outcomes: [{ index: 0, status: 'passed', exitCode: 0 }, { index: 1, status: 'passed', exitCode: 0 }] } });
    expect(result.log).toContain('first batch member'); expect(result.log).toContain('second batch member');
    await expect(access(join(f.dir, 'runs', f.msg.partId))).rejects.toThrow();
  });
  it.each([0, 9])('keeps the first failing exit while executing the later suite with exit %s', async lastExit => {
    const f = await batchFixture(['process.exit(7)', `console.log('later suite reached');process.exit(${lastExit})`]);
    const result = await runTests(f.msg, f.options);
    expect(result, result.log).toMatchObject({ ok: false, error: 'failed', exitCode: 7, environmentReceipt: { outcomes: [
      { index: 0, status: 'failed', exitCode: 7 }, { index: 1, status: lastExit === 0 ? 'passed' : 'failed', exitCode: lastExit },
    ] } });
    expect(result.log).toContain('later suite reached');
  });
  it('runs the declared once-only suite and static command without executing the batch suite', async () => {
    const f = await batchFixture(["console.log('once suite reached')", "console.log('batch suite must wait')"], true);
    const result = await runTests(f.msg, f.options);
    expect(result, result.log).toMatchObject({ ok: true, environmentReceipt: { version: 2, outcomes: [{ index: 0, status: 'passed', exitCode: 0 }, { index: 1, status: 'passed', exitCode: 0 }] } });
    expect(result.log).toContain('once suite reached'); expect(result.log).toContain('once static command'); expect(result.log).not.toContain('batch suite must wait');
  });
  it('stops preparation on failure and records the unrun command', async () => {
    const f = await batchFixture(['process.exit(8)', "console.log('batch suite must wait')"], true);
    const result = await runTests(f.msg, f.options);
    expect(result, result.log).toMatchObject({ ok: false, exitCode: 8, environmentReceipt: { outcomes: [{ index: 0, status: 'failed', exitCode: 8 }, { index: 1, status: 'not-run', exitCode: null }] } });
    expect(result.log).not.toContain('once static command'); expect(result.log).not.toContain('batch suite must wait');
  });
  it.each(['commit', 'scope'])('rejects message %s disagreement before creating an attempt or preparing the browser', async changed => {
    const f = await batchFixture(["console.log('forged source must not execute')"]); let prepared = false;
    if (changed === 'commit') f.msg.commitSha = 'f'.repeat(40);
    else f.msg.repositoryScope = { ...f.msg.repositoryScope!, companyId: '33333333-3333-4333-8333-333333333333' };
    const result = await runTests(f.msg, { ...f.options, prepareRepoBrowser: async () => { prepared = true; } });
    expect(result).toMatchObject({ ok: false, commit: null }); expect(result.log).toContain('description_mismatch'); expect(prepared).toBe(false);
    await expect(access(join(f.dir, 'runs'))).rejects.toThrow();
  });
  it.each(['cancelled', 'timeout'])('records the unfinished batch suffix after %s and removes the attempt', async reason => {
    const f = await batchFixture(["require('fs').writeFileSync('batch-started','yes');setInterval(()=>{},100)", "console.log('suffix must not execute')"]), stop = new AbortController();
    const started = join(f.dir, 'runs', f.msg.partId, 'repo', 'batch-started');
    if (reason === 'timeout') f.msg.timeoutMs = 5000;
    const running = reason === 'timeout' ? ranOut(() => runTests(f.msg, { ...f.options, signal: stop.signal }), started, 5000) : runTests(f.msg, { ...f.options, signal: stop.signal });
    if (reason === 'cancelled') {
      await eventually(async () => await readFile(started).catch(() => null) !== null);
      stop.abort(new Error('Caller cancelled the batch'));
    }
    const result = await running;
    expect(result, result.log).toMatchObject({ ok: false, error: reason, environmentReceipt: { outcomes: [
      { index: 0, status: 'failed', exitCode: null }, { index: 1, status: 'not-run', exitCode: null },
    ] } });
    expect(result.log).not.toContain('suffix must not execute');
    await expect(access(join(f.dir, 'runs', f.msg.partId))).rejects.toThrow();
  });
});

/* A runner that says how it was called, reads the files it was given and reports each of them, failing the ones named in failing. */
const vitestRunner = (failing: string[]) => `const f=require('fs'),files=JSON.parse(f.readFileSync(process.env.HH_TEST_FILES,'utf8')),failing=${JSON.stringify(failing.map(file => `./${file}`))};
console.log('vitest called',JSON.stringify(process.argv.slice(2)),JSON.stringify(files));
f.writeFileSync(process.env.HH_TEST_REPORT,JSON.stringify({files:files.map(file=>({file,status:failing.includes(file)?'failed':'passed',ms:5}))}));
process.exit(failing.length?1:0);`;
/* Two Vitest suites whose commands differ only in the project they name. */
async function vitestBatchFixture(failing: string[] = [], runner = vitestRunner(failing)) {
  const files = ['a.test.js', 'b.test.js'];
  const f = await fixture(manifest => {
    manifest.dependencies = { adapter: 'none', inputs: [], install: [], paths: [], cache: 'none' }; manifest.prepare = [];
    manifest.suites = files.map((file, index) => ({ id: `suite-${index}`, root: '.', files: [file], run: { program: 'node', args: ['runner.js', 'run', `--project=p${index}`], cwd: '.' }, split: { kind: 'vitest-shard' }, profiles: ['fast'] }));
    manifest.profiles[0]!.requiredSuiteIds = manifest.suites.map(suite => suite.id);
    manifest.execution = { version: 2 };
  }, { 'runner.js': runner, ...Object.fromEntries(files.map(file => [file, '// a test file'])) });
  f.msg.environment!.selection = { kind: 'batch', version: 2, expectedCommitSha: f.msg.commitSha!, selections: files.map((file, index) => ({ kind: 'suite', suiteId: `suite-${index}`, files: [file], shard: { index: 1, count: 2 } })) };
  return { ...f, options: { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} } };
}
describe('Vitest suites of one part', () => {
  it('run as one command over the projects and files of them all', async () => {
    const f = await vitestBatchFixture();
    const result = await runTests(f.msg, f.options);
    expect(result, result.log).toMatchObject({ ok: true, environmentReceipt: { outcomes: [{ index: 0, status: 'passed', exitCode: 0 }, { index: 1, status: 'passed', exitCode: 0 }] } });
    expect(result.log.match(/vitest called/g)).toHaveLength(1);
    expect(result.log).toContain('vitest called ["run","--project=p0","--project=p1","--shard=1/2"] ["./a.test.js","./b.test.js"]');
    expect(result.files).toEqual([{ suiteId: 'suite-0', file: 'a.test.js', status: 'passed', ms: 5 }, { suiteId: 'suite-1', file: 'b.test.js', status: 'passed', ms: 5 }]);
  });
  it('keep what one suite proved when a file of another fails', async () => {
    const f = await vitestBatchFixture(['b.test.js']);
    const result = await runTests(f.msg, f.options);
    expect(result, result.log).toMatchObject({ ok: false, error: 'failed', exitCode: 1, environmentReceipt: { outcomes: [{ index: 0, status: 'passed', exitCode: 0 }, { index: 1, status: 'failed', exitCode: 1 }] } });
    expect(result.files).toEqual([{ suiteId: 'suite-0', file: 'a.test.js', status: 'passed', ms: 5 }, { suiteId: 'suite-1', file: 'b.test.js', status: 'failed', ms: 5 }]);
  });
  it('prove nothing of either suite when the command fails without naming a file', async () => {
    const f = await vitestBatchFixture([], "console.log('vitest called');process.exit(3);");
    const result = await runTests(f.msg, f.options);
    expect(result, result.log).toMatchObject({ ok: false, exitCode: 3, environmentReceipt: { outcomes: [{ index: 0, status: 'failed', exitCode: 3 }, { index: 1, status: 'failed', exitCode: 3 }] } });
    expect(result.files).toBeUndefined();
  });
  it('run one after another when their commands differ in more than their projects', async () => {
    const f = await vitestBatchFixture(), selection = f.msg.environment!.selection;
    if (selection.kind === 'batch') selection.selections[1]!.shard = { index: 2, count: 2 };
    const result = await runTests(f.msg, f.options);
    expect(result.log.match(/vitest called/g)).toHaveLength(2);
  });
});


async function mutationProductFixture(problem: 'valid' | 'missing' | 'wrong-head' | 'missing-files' | 'failed-file' | 'duplicate-file') {
  const candidateRun = { program: 'node', args: ['narrow.cjs', '--base', '{baseCommit}', '--head', '{commit}', '--plan-file', '{planFile}'], cwd: '.' };
  const f = await fixture(manifest => {
    manifest.suites = [{ id: 'mutation', root: '.', files: ['logic.ts'], run: { program: 'node', args: ['broad.cjs'], cwd: '.' }, split: { kind: 'json-file' }, profiles: ['fast'] }];
    manifest.profiles[0]!.requiredSuiteIds = ['mutation'];
    manifest.mutation = { status: 'supported', tool: 'mutator', language: 'typescript', command: candidateRun, candidateRun, sourcePaths: ['logic.ts'], fastTestPaths: ['judge.test.ts'], coverageCommands: [candidateRun], coverageFiles: ['coverage.json'] };
  }, {
    'logic.ts': 'export function total(n: number) { return n + 1; }\n',
    'judge.test.ts': "import { it, expect } from 'vitest';\nimport { total } from './logic.js';\nit('total', () => expect(total(1)).toBe(3));\n",
    'broad.cjs': "throw Error('A candidate must never run the broad command.');",
    'narrow.cjs': `const fs=require('node:fs'),args=process.argv.slice(2),arg=flag=>args[args.indexOf(flag)+1];
const base=arg('--base'),head=arg('--head'),plan=JSON.parse(fs.readFileSync(arg('--plan-file'),'utf8'));
if(plan.base!==base||plan.sha!==head)throw Error('Wrong bound delta');
const files=JSON.parse(fs.readFileSync(process.env.HH_TEST_FILES,'utf8'));
if(JSON.stringify(files)!==JSON.stringify(['./logic.ts']))throw Error('Wrong selected sources');
const selection={version:1,status:'ready',baseCommit:base,commit:${problem === 'wrong-head' ? "'f'.repeat(40)" : 'head'},selected:[{file:'logic.ts',name:'total',startLine:1,endLine:1,lines:[1],tests:['judge.test.ts'],reason:'changed_pure_function'}],excluded:[],problems:[]};
const filesReport=${problem === 'missing-files' ? '[]' : problem === 'duplicate-file' ? "[{file:'logic.ts',status:'passed'},{file:'logic.ts',status:'passed'}]" : `[{file:'logic.ts',status:'${problem === 'failed-file' ? 'failed' : 'passed'}'}]`};
fs.writeFileSync(process.env.HH_TEST_REPORT,JSON.stringify({files:filesReport,${problem === 'missing' ? '' : 'selection'}}));
console.log('narrow candidate',base,head);`,
  });
  const baseCommit = f.msg.commitSha!;
  await writeFile(join(f.source, 'logic.ts'), 'export function total(n: number) { return n + 2; }\n');
  execFileSync('git', ['-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.test', 'commit', '-qam', 'Candidate'], { cwd: f.source, stdio: 'pipe' });
  const commitSha = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: f.source, encoding: 'utf8' }).trim();
  const metadata = await describeTestEnvironment(f.msg.repo!, f.msg.repositoryScope!, commitSha, { cacheRoot: join(f.dir, 'cache'), deadline: Date.now() + NEVER_MS, signal: new AbortController().signal, log: () => {} }, undefined, baseCommit);
  f.msg.commitSha = commitSha;
  f.msg.environment = { snapshot: { description: metadata.description, profile: 'fast', candidate: { baseCommit, fingerprints: metadata.fingerprints!, baseFingerprints: metadata.baseFingerprints!.fingerprints, mutation: metadata.mutation! } },
    selection: { kind: 'suite', suiteId: 'mutation', files: ['logic.ts'] } };
  return { ...f, baseCommit, commitSha };
}

it.each(['valid', 'missing', 'wrong-head', 'missing-files', 'failed-file', 'duplicate-file'] as const)('records only actual bound mutation results through product execution: %s', async problem => {
  const f = await mutationProductFixture(problem);
  const done = await runTests(f.msg, { dir: f.dir, proc: join(f.root, 'proc'), user: { uid: sharedState.jobUid, gid: sharedState.jobUid }, hidden: [], prepareRepoBrowser: async () => {} });
  expect(done.log).toContain('narrow candidate');
  if (problem === 'valid') {
    expect(done, done.log).toMatchObject({ ok: true, environmentReceipt: { mutations: [{ suiteId: 'mutation', selection: { baseCommit: f.baseCommit, commit: f.commitSha, selected: [{ name: 'total', lines: [1] }] }, files: [{ file: 'logic.ts', status: 'passed' }] }] } });
    expect(done.files).toEqual([{ suiteId: 'mutation', file: 'logic.ts', status: 'passed' }]);
  } else expect(done, done.log).toMatchObject({ ok: false, error: 'failed' });
});
