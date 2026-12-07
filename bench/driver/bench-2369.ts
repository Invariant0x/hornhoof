/* №2372 / №2369: synthetic scenarios for the disk budget, host reserve, rotation and protection of the candidate (#2367).
   Runs the candidate's own disk modules (the book, admission, cleaning plan and run) on a bounded filesystem the stand
   gives, with synthetic data only. Needs the repository built: npm ci, then `npm run build -w packages/protocol`.

   Usage (from the repository root):
     BENCH_ROOT=/mnt/bench-fs/fixtures BENCH_EVIDENCE=/mnt/evidence CANDIDATE_SHA=<40 hex> npx tsx bench/driver/bench-2369.ts <scenario>
   Scenarios: Q10 Q20 PAR RES WADM ROT KEEP SCOPE all keep-verify
   Receipts: $BENCH_EVIDENCE/receipts.jsonl, one JSON per line, two kinds: "measure" (the #2371 template) and "scenario". */
import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, closeSync, existsSync, fsyncSync, linkSync, lstatSync, mkdirSync, openSync, readdirSync, readFileSync, readlinkSync, rmSync, statfsSync, utimesSync, writeFileSync, writeSync } from 'node:fs';
import { join } from 'node:path';
import { DISK_BUDGETS, admissionWords, admitWrite, measured, physicalUse, type Admission, type AdmitInput, type DiskMeasure, type DiskObject, type DiskWeight } from '@hornhoof/protocol';
import { DiskLedger, type Admissions, type PassBook } from '../../apps/node/src/disk/ledger.js';
import { planCleanup, type CleanupPlan } from '../../apps/node/src/disk/cleanup-plan.js';
import { gitGuard, lookAt, occupiedBytes, runCleanup, type CleanupArea, type CleanupEntry, type CleanupLive } from '../../apps/node/src/disk/cleanup-run.js';
import { agentGit, processPaths } from '../../apps/node/src/task-copies.js';

const TASK = 2372;
const DAY = 24 * 3600_000;
const MIB = 1024 * 1024;
const WEIGHTS: DiskWeight[] = ['turn', 'light', 'heavy'];

const need = (name: string): string => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is required`);
  return value;
};
const ROOT = need('BENCH_ROOT');
const EVIDENCE = need('BENCH_EVIDENCE');
const SHA = process.env.CANDIDATE_SHA ?? 'unset';
const RUN_ID = process.env.BENCH_RUN_ID ?? `run-${new Date().toISOString().replace(/[-:.]/g, '').slice(0, 15)}`;
const STAND_ID = process.env.STAND_ID ?? null;
/* BENCH_BOUNDED=1: BENCH_ROOT is the mount of a small dedicated filesystem, so the host's figures are its own statfs and a
   write past its room really meets ENOSPC. Otherwise the figures are synthetic and what needs a real limit stays OPEN. */
const BOUNDED = process.env.BENCH_BOUNDED === '1';
const MODE = BOUNDED ? 'bounded-fs' : 'dir-mode';
const FS_TOTAL = (() => {
  const fs = statfsSync(ROOT);
  return fs.blocks * fs.bsize;
})();
/* One unit: a tenth of a nominal GB of the budget. 10 GB is 10 units, 20 GB is 20 units, on a disk of 40 units. */
const UNIT = Number(process.env.BENCH_UNIT_BYTES ?? Math.floor(FS_TOTAL / 40));
const SCALE_TOTAL = BOUNDED ? FS_TOTAL : UNIT * 40;
const RESERVE = Math.round(SCALE_TOTAL * 0.2);
const scaled = (nominal: number) => Math.round((nominal / 10_000_000_000) * 10 * UNIT);

mkdirSync(EVIDENCE, { recursive: true });
const RECEIPTS = join(EVIDENCE, 'receipts.jsonl');
const utc = () => new Date().toISOString();
const row = (value: object) => appendFileSync(RECEIPTS, `${JSON.stringify(value)}\n`);

type Check = { name: string; expected: unknown; observed: unknown; pass: boolean | null };
class Scenario {
  readonly checks: Check[] = [];
  readonly notes: string[] = [];
  private readonly start = utc();
  constructor(readonly id: string) {}
  /* pass null: this check could not be made here and stays open. */
  check(name: string, expected: unknown, observed: unknown, pass: boolean | null): void {
    this.checks.push({ name, expected, observed, pass });
  }
  eq(name: string, expected: unknown, observed: unknown): void {
    this.check(name, expected, observed, JSON.stringify(expected) === JSON.stringify(observed));
  }
  note(text: string): void {
    this.notes.push(text);
  }
  end(): 'PASS' | 'FAIL' | 'OPEN' {
    const verdict = this.checks.some(c => c.pass === false) ? 'FAIL' : this.checks.some(c => c.pass === null) ? 'OPEN' : 'PASS';
    row({ kind: 'scenario', task: TASK, run_id: RUN_ID, scenario: this.id, mode: MODE, candidate_sha: SHA, stand_id: STAND_ID, utc_start: this.start, utc_end: utc(), unit_bytes: UNIT, verdict, checks: this.checks, notes: this.notes });
    console.log(`${this.id} ${verdict}${this.checks.filter(c => c.pass === false).map(c => `\n  FAIL ${c.name}: expected ${JSON.stringify(c.expected)} observed ${JSON.stringify(c.observed)}`).join('')}`);
    return verdict;
  }
}

/* A measure of the filesystem a path is on, in the #2371 template. */
function measure(scenario: string, phase: string, path: string, layer: 'host' | 'docker_vm', role: string, raw?: string): void {
  const fs = statfsSync(path);
  const total = fs.blocks * fs.bsize;
  let source: string | null = null;
  let mount: string | null = null;
  try {
    [source, mount] = execFileSync('findmnt', ['-n', '-o', 'SOURCE,TARGET', '-T', path], { encoding: 'utf8' }).trim().split(/\s+/) as [string, string];
  } catch {
    /* No findmnt: the fields stay null. */
  }
  row({
    kind: 'measure', task: TASK, run_id: RUN_ID, scenario, phase, utc: utc(), units: 'B', stand_id: STAND_ID, engine_id: null, candidate_sha: SHA, mode: MODE,
    command: `statfs ${path} (total = f_blocks*f_bsize, available = f_bavail*f_bsize, used = (f_blocks-f_bfree)*f_bsize)`, exit_code: 0,
    scope: { layer, role, tenant_id: null, installation_id: null, device: source, mount, path },
    values: { declared_docker_bytes: null, filesystem_total_bytes: total, filesystem_used_bytes: (fs.blocks - fs.bfree) * fs.bsize, filesystem_available_bytes: fs.bavail * fs.bsize, host_reserve_bytes: RESERVE, logical_file_bytes: null, filesystem_allocated_file_bytes: null, physical_backend_allocated_bytes: null },
    status: 'measured', missing_reason: null, physical_backend_source: null, physical_backend_sample_utc: null, raw_ref: raw ?? null, checkpoint_sha256: null, payload_status: null,
    notes: 'File blocks reported by the filesystem do not fill physical_backend_allocated_bytes.',
  });
}

/* Where the fixtures of one scenario run, fresh each time. */
function fresh(id: string): { dir: string; ledger: string; a: string; b: string } {
  const dir = join(ROOT, RUN_ID, id);
  rmSync(dir, { recursive: true, force: true });
  const ledger = join(dir, 'ledger');
  const a = join(dir, 'company-a');
  const b = join(dir, 'company-b');
  for (const path of [ledger, a, b]) mkdirSync(path, { recursive: true });
  return { dir, ledger, a, b };
}

const hostMeasure = (dir: string): DiskMeasure => {
  const now = new Date();
  if (BOUNDED) {
    const fs = statfsSync(ROOT);
    return measured('host', 'hostMount', { total: fs.blocks * fs.bsize, free: fs.bavail * fs.bsize }, now);
  }
  /* Synthetic: a disk of 40 units less what the run's folder takes, counted from its files. */
  return measured('host', 'hostMount', { total: SCALE_TOTAL, free: Math.max(0, SCALE_TOTAL - folderBlocks(dir)) }, now);
};
const NO_VM = (): DiskMeasure => measured('dockerVm', 'node', { total: 1_000_000_000_000, free: 1_000_000_000_000 }, new Date());

/* The blocks that come back when these folders go: an inode counts when every link of it is in them. */
function freedBlocks(paths: string[]): number {
  const found = new Map<string, { blocks: number; nlink: number; here: number }>();
  const take = (full: string, directory: boolean) => {
    const st = lstatSync(full);
    const key = `${st.dev}:${st.ino}`;
    const was = found.get(key) ?? { blocks: st.blocks * 512, nlink: directory ? 1 : st.nlink, here: 0 };
    was.here++;
    found.set(key, was);
  };
  const visit = (at: string) => {
    take(at, true); /* a folder's own blocks come back with it, as the candidate counts them */
    for (const entry of readdirSync(at, { withFileTypes: true })) {
      const full = join(at, entry.name);
      if (entry.isDirectory()) visit(full);
      else take(full, false);
    }
  };
  for (const path of paths) visit(path);
  return [...found.values()].reduce((sum, f) => sum + (f.here >= f.nlink ? f.blocks : 0), 0);
}

/* What the files under a folder occupy, each inode once, by their blocks. */
function folderBlocks(path: string): number {
  const seen = new Set<string>();
  let sum = 0;
  const visit = (at: string) => {
    for (const entry of readdirSync(at, { withFileTypes: true })) {
      const full = join(at, entry.name);
      const st = lstatSync(full);
      if (entry.isDirectory()) visit(full);
      else if (!seen.has(`${st.dev}:${st.ino}`)) {
        seen.add(`${st.dev}:${st.ino}`);
        sum += st.blocks * 512;
      }
    }
  };
  if (existsSync(path)) visit(path);
  return sum;
}

type Limits = { limit: number; reserve: number; host: () => DiskMeasure; vm: () => DiskMeasure };
/* Admission as the node asks it of the book. limit overrides the book's budget where a scaled one is tested; the book itself
   keeps 10 or 20 GB, which is all it accepts. */
const admitWith = (limits: Limits, held?: string[]) => (book: { limitBytes: number; usedBytes: number; reservedBytes: number; held: string[] }, bytes: number, weight: DiskWeight): Admission => {
  const input: AdmitInput = {
    budget: { limitBytes: limits.limit, usedBytes: book.usedBytes, reservedBytes: book.reservedBytes },
    host: limits.host(), dockerVm: limits.vm(), hostReserveBytes: limits.reserve, vmThresholdBytes: 0,
    request: { bytes, weight }, held: held ?? book.held, now: new Date(),
  };
  return admitWrite(input);
};
/* What a pass of a node decides for each weight, as the node's own pass does. */
const decideWith = (limits: Limits) => (book: PassBook): Admissions =>
  Object.fromEntries(WEIGHTS.map(weight => [weight, admitWith(limits, book.held[weight])({ limitBytes: book.limitBytes, usedBytes: book.usedBytes, reservedBytes: book.reservedBytes, held: book.held[weight] }, 0, weight)])) as Admissions;

type Who = { installation: string; companyId: string };
const A1: Who = { installation: 'install-a1', companyId: 'company-a' };
const A2: Who = { installation: 'install-a2', companyId: 'company-a' };
const B1: Who = { installation: 'install-b1', companyId: 'company-b' };

async function ask(ledger: DiskLedger, limits: Limits, who: Who, weight: DiskWeight, bytes: number): Promise<{ id: string | null; admission: Admission }> {
  return ledger.allocate({ ...who, kind: 'check', bytes, weight }, (book, requested) => admitWith(limits)(book, requested, weight));
}

/* ---------- Q10 / Q20: the budget in its nominal bytes, as the book counts it ---------- */
async function budgetScenario(id: 'Q10' | 'Q20', limit: number, fill: Who[], other: Who): Promise<'PASS' | 'FAIL' | 'OPEN'> {
  const s = new Scenario(id);
  const { ledger: dir } = fresh(id);
  const ledger = new DiskLedger({ dir });
  await ledger.setBudget({ limitBytes: limit, hostReserveBytes: 15_000_000_000 });
  const limits: Limits = { limit, reserve: 15_000_000_000, host: () => measured('host', 'hostMount', { total: 1e12, free: 1e12 }, new Date()), vm: NO_VM };
  const decide = decideWith(limits);
  s.note('Nominal bytes: no file is written, the accounting is fed by the passes of each installation (ownBytes) and by the asks; the host figures are synthetic and ample.');
  s.note(`Budget ${limit} B is a bound of the whole machine in the candidate's book (DISK_BUDGETS ${DISK_BUDGETS.join('/')}); it is not a bound per company.`);
  const [first, second] = [fill[0]!, fill[1] ?? fill[0]!];
  const own = fill.length > 1 ? [0.4, 0.3] : [0.7, 0];
  await ledger.pass(`node:${first.installation}`, { ownBytes: own[0]! * limit }, decide);
  if (fill.length > 1) await ledger.pass(`node:${second.installation}`, { ownBytes: own[1]! * limit }, decide);
  await ledger.pass(`node:${other.installation}`, { ownBytes: 0 }, decide);
  const used = 0.7 * limit;
  const below = await ask(ledger, limits, first, 'heavy', 0.2 * limit);
  s.eq('below the limit: a heavy ask is let in', 'allowed', below.admission.status);
  const exact = await ask(ledger, limits, second, 'heavy', Math.round(limit - used - 0.2 * limit));
  s.eq('exactly at the limit (used + reserved + ask = limit): let in', 'allowed', exact.admission.status);
  const book = await ledger.read();
  s.eq('the book holds both asks as reserved', Math.round(limit - used), book.entries.reduce((sum, e) => sum + e.bytes, 0));
  const over = await ask(ledger, limits, first, 'heavy', 1);
  s.eq('one byte over the limit: stopped by budget_exhausted', ['stopped', 'budget_exhausted'], [over.admission.status, over.admission.reasons.find(r => r.effect === 'stop')?.code]);
  const entriesBefore = (await ledger.read()).entries.length;
  const repeat = await ask(ledger, limits, first, 'heavy', Math.round(0.05 * limit));
  s.eq('repeating a spending ask without freeing room: stopped again, nothing reserved', [ 'stopped', entriesBefore ], [repeat.admission.status, (await ledger.read()).entries.length]);
  const stopReason = over.admission.reasons.find(r => r.code === 'budget_exhausted');
  s.eq('stop reason figures: actual = used + reserved + ask, threshold = limit', [limit + 1, limit], [stopReason?.actualBytes, stopReason?.thresholdBytes]);
  row({ kind: 'signal', task: TASK, run_id: RUN_ID, scenario: id, utc: utc(), recipient: `owner of ${first.companyId}`, source: 'admissionWords(reason)', text: stopReason ? admissionWords(stopReason) : null });
  s.check('delivery of the signal to the owner (server events, mail, screen)', 'delivered to the owner of the company that spent it, none to the other', 'not run: needs the server and its database; the words and reason are recorded in the signal row', null);
  const turn = await ask(ledger, limits, first, 'turn', 1);
  s.eq('a turn at the spent budget is let in with a warning (turns go on)', ['warning', true], [turn.admission.status, turn.id !== null]);
  const light = await ask(ledger, limits, first, 'light', 1);
  s.eq('a light check at the spent budget is let in with a warning', 'warning', light.admission.status);
  const rival = await ask(ledger, limits, other, 'heavy', 1);
  const rivalStop = rival.admission.reasons.find(r => r.effect === 'stop');
  s.eq(`F1 (by design, #2367: one budget per machine): the other company (${other.companyId}) is stopped too, by budget_exhausted`, ['stopped', 'budget_exhausted'], [rival.admission.status, rivalStop?.code]);
  const words = rivalStop ? admissionWords(rivalStop) : '';
  s.check('F1: the stopped company is told the reason: the machine budget is spent, its threshold and how to resume', 'text names the budget, the threshold and a resume figure', { thresholdBytes: rivalStop?.thresholdBytes, resume: rivalStop?.resume, words }, Boolean(rivalStop && rivalStop.thresholdBytes === limit && 'usedAtMostBytes' in rivalStop.resume && /budget/i.test(words) && /clean up|until at most/i.test(words)));
  row({ kind: 'signal', task: TASK, run_id: RUN_ID, scenario: id, utc: utc(), recipient: `owner of ${other.companyId} (stopped by the machine budget)`, source: 'admissionWords(reason)', text: words || null });
  s.note('F1 is the design of #2367 (decision of its owner): the budget is the machine\'s, a spent budget stops heavy work of every company; no share per company in this release. What is checked is that the stopped company gets the reason. What the owner of the machine and of each company is shown through the product is checked after #2393 (needs the server).');
  /* A pass of a node sees the spent budget (leases included) and the book holds that stop for the next asks. */
  await ledger.pass(`node:${first.installation}`, { ownBytes: Math.round(own[0]! * limit) }, decide);
  s.eq('a pass at the spent budget records the stop as held for heavy work', true, (await ledger.read()).held.heavy.includes('budget_exhausted'));
  for (const entry of (await ledger.read()).entries) await ledger.release(entry.id);
  /* Resume only with a tenth to spare: the pass that saw the stop holds it until used + ask <= 0.9 limit. */
  await ledger.pass(`node:${first.installation}`, { ownBytes: Math.round(0.95 * limit) }, decide);
  if (second !== first) await ledger.pass(`node:${second.installation}`, { ownBytes: 0 }, decide);
  const near = await ask(ledger, limits, first, 'heavy', Math.round(0.02 * limit));
  await ledger.pass(`node:${first.installation}`, { ownBytes: Math.round(0.85 * limit) }, decide);
  const clear = await ask(ledger, limits, first, 'heavy', Math.round(0.02 * limit));
  s.eq('after the stop: still held at 0.95 x limit (no spare), let in at 0.85 x limit', ['stopped', 'allowed'], [near.admission.status, clear.admission.status]);
  for (const entry of (await ledger.read()).entries) await ledger.release(entry.id);
  return s.end();
}

/* ---------- physical scenarios on the bounded filesystem ---------- */
const CHUNK = Buffer.alloc(MIB, 0x5a);
/* A file written whole, never sparse, and flushed. Returns the logical bytes and the blocks it takes, or the error code a
   write past the room met. */
function writeFile(path: string, bytes: number): { logical: number; allocated: number; error: string | null } {
  mkdirSync(join(path, '..'), { recursive: true });
  const fd = openSync(path, 'w');
  let done = 0;
  let error: string | null = null;
  try {
    while (done < bytes) {
      const n = Math.min(CHUNK.length, bytes - done);
      done += writeSync(fd, CHUNK, 0, n);
    }
    fsyncSync(fd);
  } catch (err) {
    error = (err as NodeJS.ErrnoException).code ?? String(err);
  } finally {
    closeSync(fd);
  }
  return { logical: done, allocated: lstatSync(path).blocks * 512, error };
}

type OpResult = { op: string; who: string; weight: DiskWeight; bytes: number; status: Admission['status']; reasons: string[]; written: number; allocated: number; error: string | null; id: string | null };
/* One spending operation as the node does it: ask the book, write, show the bytes to the book, release the lease. gap: the
   lease is released before the pass shows what was written, as a node that waits for its next pass does. */
async function spend(ledger: DiskLedger, limits: Limits, dir: string, who: Who, name: string, bytes: number, gap = false): Promise<OpResult> {
  const { id, admission } = await ask(ledger, limits, who, 'heavy', bytes);
  const base = { op: name, who: who.installation, weight: 'heavy' as const, bytes, status: admission.status, reasons: admission.reasons.map(r => r.code), id };
  if (!id) return { ...base, written: 0, allocated: 0, error: null };
  const target = join(dir, who.installation, name);
  const w = writeFile(target, bytes);
  const show = () => ledger.pass(`node:${who.installation}`, { ownBytes: folderBlocks(join(dir, who.installation)) }, decideWith(limits));
  if (gap) {
    await ledger.release(id);
    await show();
  } else {
    await show();
    await ledger.release(id);
  }
  return { ...base, written: w.logical, allocated: w.allocated, error: w.error };
}

async function parWorker(spec: { dir: string; ledgerDir: string; who: Who; ops: number[]; limit: number; gap: boolean; barrier: string }): Promise<void> {
  const ledger = new DiskLedger({ dir: spec.ledgerDir });
  const limits: Limits = { limit: spec.limit, reserve: RESERVE, host: () => hostMeasure(spec.dir), vm: NO_VM };
  while (!existsSync(spec.barrier)) await new Promise(r => setTimeout(r, 2));
  for (const [i, bytes] of spec.ops.entries()) console.log(JSON.stringify(await spend(ledger, limits, spec.dir, spec.who, `op-${i}.bin`, bytes, spec.gap)));
}

function runWorker(spec: object): Promise<OpResult[]> {
  return new Promise((resolve, reject) => {
    const child: ChildProcess = spawn(process.execPath, [...process.execArgv, process.argv[1]!, 'par-worker', JSON.stringify(spec)], { env: process.env, stdio: ['ignore', 'pipe', 'inherit'] });
    let out = '';
    child.stdout!.on('data', d => (out += d));
    child.on('error', reject);
    child.on('close', code => (code === 0 ? resolve(out.trim().split('\n').filter(Boolean).map(l => JSON.parse(l) as OpResult)) : reject(new Error(`worker exited ${code}`))));
  });
}

async function parScenario(id: string, gap: boolean): Promise<'PASS' | 'FAIL' | 'OPEN'> {
  const s = new Scenario(id);
  const { dir, ledger: ledgerDir } = fresh(id);
  const ledger = new DiskLedger({ dir: ledgerDir });
  await ledger.setBudget({ limitBytes: DISK_BUDGETS[0], hostReserveBytes: RESERVE });
  const limit = scaled(DISK_BUDGETS[0]);
  measure(id, 'before', ROOT, 'host', 'guest filesystem');
  /* A and B demand more than the budget between them, each op crossing the rest of it. */
  const plan: { who: Who; ops: number[] }[] = [
    { who: A1, ops: [2, 2, 2].map(u => u * UNIT) }, { who: A2, ops: [2, 2, 2].map(u => u * UNIT) }, { who: B1, ops: [1, 1, 2].map(u => u * UNIT) },
  ];
  const barrier = join(dir, 'go');
  const running = plan.map(p => runWorker({ dir, ledgerDir, who: p.who, ops: p.ops, limit, gap, barrier }));
  await new Promise(r => setTimeout(r, 1500));
  writeFileSync(barrier, utc());
  const all = (await Promise.all(running)).flat();
  for (const r of all) row({ kind: 'operation', task: TASK, run_id: RUN_ID, scenario: id, ...r });
  const admitted = all.filter(r => r.id);
  const refused = all.filter(r => !r.id);
  const admittedBytes = admitted.reduce((sum, r) => sum + r.bytes, 0);
  const onDisk = [A1, A2, B1].reduce((sum, who) => sum + folderBlocks(join(dir, who.installation)), 0);
  s.check('the demand is more than the budget (the series crosses the line)', `> ${limit}`, all.reduce((sum, r) => sum + r.bytes, 0), all.reduce((sum, r) => sum + r.bytes, 0) > limit);
  s.check(gap ? 'INFO the admitted bytes with the lease released before the pass (the gap)' : 'admitted bytes do not pass the scaled budget', `<= ${limit}`, admittedBytes, gap ? null : admittedBytes <= limit);
  if (gap) s.note(`gap variant: admitted ${admittedBytes} B of a budget of ${limit} B; ${admittedBytes > limit ? 'OVERCOMMIT seen: a node that releases its lease before its pass shows the bytes lets in more than the budget' : 'no overcommit seen in this run'}. Recorded as a finding, not a failure of the main series.`);
  s.eq('every refused op was stopped by budget_exhausted, none by the reserve', true, refused.every(r => r.reasons.includes('budget_exhausted') && !r.reasons.includes('host_reserve')));
  s.eq('bytes on disk match what was let in and written (no loss, no double count)', admittedBytes, all.reduce((sum, r) => sum + r.written, 0));
  s.check('physical blocks on disk are at least the admitted bytes', `>= ${admittedBytes}`, onDisk, onDisk >= admittedBytes);
  const book = await ledger.read();
  s.eq('no lease left in the book after the series', 0, book.entries.length);
  const accounted = Object.values(book.usage).reduce((sum, u) => sum + u.bytes, 0);
  s.check('usage the passes show equals the blocks of the three installations', onDisk, accounted, accounted === onDisk);
  s.check('no write met ENOSPC', null, all.map(r => r.error).filter(Boolean), all.every(r => !r.error));
  s.eq('company B was not charged for A: B written equals the B ops let in', all.filter(r => r.who === B1.installation && r.id).reduce((sum, r) => sum + r.bytes, 0), folderBlocks(join(dir, B1.installation)) - 0 > 0 ? all.filter(r => r.who === B1.installation).reduce((sum, r) => sum + r.written, 0) : 0);
  measure(id, 'after', ROOT, 'host', 'guest filesystem');
  return s.end();
}

/* ---------- RES: the host's reserve ---------- */
async function reserveScenario(): Promise<'PASS' | 'FAIL' | 'OPEN'> {
  const s = new Scenario('RES');
  const { dir, ledger: ledgerDir } = fresh('RES');
  const ledger = new DiskLedger({ dir: ledgerDir });
  await ledger.setBudget({ limitBytes: DISK_BUDGETS[1], hostReserveBytes: RESERVE });
  const limits: Limits = { limit: scaled(DISK_BUDGETS[1]), reserve: RESERVE, host: () => hostMeasure(dir), vm: NO_VM };
  const q = Math.max(MIB, Math.round(UNIT / 10));
  const free = () => limits.host().freeBytes ?? 0;
  const filler = join(dir, 'filler');
  let n = 0;
  const grain = Math.max(65536, Math.round(q / 8) - (Math.round(q / 8) % 4096));
  /* Fill, by stand fillers only, until the free room is a half ask over the reserve. */
  for (;;) {
    const room = free() - RESERVE - Math.round(q / 2);
    if (room < 4096) break;
    writeFile(join(filler, `f${n++}.bin`), Math.min(room > 40 * q ? 20 * q : grain, room - (room % 4096)));
  }
  measure('RES', 'near-reserve', ROOT, 'host', 'host reserve (stand filler)');
  const decide = decideWith(limits);
  await ledger.pass(`node:${A1.installation}`, { ownBytes: 0 }, decide);
  const f0 = free();
  s.check('precondition: the free room is within one ask over the reserve', `[${RESERVE}, ${RESERVE + q})`, f0, f0 >= RESERVE && f0 - q < RESERVE);
  const heavy = await ask(ledger, limits, A1, 'heavy', q);
  const turn = await ask(ledger, limits, B1, 'turn', q);
  s.eq('a heavy ask is stopped by host_reserve', ['stopped', 'host_reserve'], [heavy.admission.status, heavy.admission.reasons.find(r => r.effect === 'stop')?.code]);
  s.eq('a turn is stopped by host_reserve too (nothing that writes goes past it)', 'stopped', turn.admission.status);
  const hostReason = heavy.admission.reasons.find(r => r.code === 'host_reserve');
  row({ kind: 'signal', task: TASK, run_id: RUN_ID, scenario: 'RES', utc: utc(), recipient: 'owner of the machine', source: 'admissionWords(reason)', text: hostReason ? admissionWords(hostReason) : null });
  s.check('the reserve is kept: the stopped asks wrote nothing and the measured free room stays at or over it', `>= ${RESERVE}`, free(), free() >= RESERVE);
  s.eq('nothing was reserved by the stopped asks', 0, (await ledger.read()).entries.length);
  /* The stand filler (not a spending operation) takes the room under the reserve, so a pass sees it and the book holds it. */
  for (let i = 0; i < 8; i++) writeFile(join(filler, `f${n++}.bin`), Math.max(4096, grain - (grain % 4096)));
  await ledger.pass(`node:${A1.installation}`, { ownBytes: 0 }, decide);
  s.check('a pass with the room under the reserve records host_reserve as held', true, (await ledger.read()).held.heavy.includes('host_reserve'), (await ledger.read()).held.heavy.includes('host_reserve'));
  const dropTo = (target: number) => {
    const files = existsSync(filler) ? readdirSync(filler).sort((x, y) => Number(x.slice(1, -4)) - Number(y.slice(1, -4))) : [];
    while (free() < target && files.length) rmSync(join(filler, files.pop()!));
  };
  /* Room above the reserve but without a tenth to spare: still held. */
  dropTo(RESERVE + 2 * q);
  const held = await ask(ledger, limits, A1, 'heavy', q);
  if (held.id) await ledger.release(held.id);
  s.check('above the reserve but without a tenth to spare: still stopped (the stop is held)', 'stopped while free - ask < 1.1 x reserve', { free: free(), status: held.admission.status }, free() - q < Math.round(RESERVE * 1.1) ? held.admission.status === 'stopped' : null);
  dropTo(Math.round(RESERVE * 1.1) + 4 * q);
  const back = await ask(ledger, limits, A1, 'heavy', q);
  s.eq('with the stand room released the spending ask is let in again', 'allowed', back.admission.status);
  s.eq('the book shows its lease', 1, (await ledger.read()).entries.length);
  if (back.id) await ledger.release(back.id);
  /* A write past the room really meets the limit of the filesystem. */
  if (BOUNDED) {
    const over = writeFile(join(dir, 'past-the-room.bin'), free() + 64 * MIB);
    s.check('a write past the filesystem room fails with ENOSPC on the bounded device', 'ENOSPC', over.error, over.error === 'ENOSPC' || over.error === 'EDQUOT');
    rmSync(join(dir, 'past-the-room.bin'), { force: true });
  } else s.check('a write past the filesystem room fails with ENOSPC on the bounded device', 'ENOSPC', 'dir-mode: no bounded device', null);
  rmSync(filler, { recursive: true, force: true });
  measure('RES', 'after-release', ROOT, 'host', 'host reserve (stand filler)');
  return s.end();
}

/* ---------- WADM: heavy writes of both companies through the book's admission, down to the host reserve ---------- */
/* Asked for by the head of operations after the stand finding (a heavy write of both companies, admitted by the product, stops
   at the host reserve and both databases stay up). Here the admission is the candidate's library call (DiskLedger.allocate with
   admitWrite, as the node's askRoom does it); the stand's own step has to use the product's call when the head of development
   names it. A database is modelled by a real sqlite file and a process that holds it open (running = the process is alive). */
async function writeAdmitScenario(): Promise<'PASS' | 'FAIL' | 'OPEN'> {
  const s = new Scenario('WADM');
  const { dir, ledger: ledgerDir, a, b } = fresh('WADM');
  const ledger = new DiskLedger({ dir: ledgerDir });
  await ledger.setBudget({ limitBytes: DISK_BUDGETS[1], hostReserveBytes: RESERVE });
  /* The budget is far above what the writers can reach, so the host reserve is what stops them. */
  const limits: Limits = { limit: scaled(DISK_BUDGETS[1]), reserve: RESERVE, host: () => hostMeasure(dir), vm: NO_VM };
  const free = () => limits.host().freeBytes ?? 0;
  const q = Math.max(MIB, Math.round(UNIT / 10));
  const dbs = [{ who: A1, path: join(a, 'db', 'data.sqlite3'), hold: null as ChildProcess | null, sum: '' }, { who: B1, path: join(b, 'db', 'data.sqlite3'), hold: null as ChildProcess | null, sum: '' }];
  for (const d of dbs) {
    mkdirSync(join(d.path, '..'), { recursive: true });
    sqliteMake(d.path);
    d.sum = sha(d.path);
    d.hold = holdOpen(d.path);
  }
  await new Promise(resolve => setTimeout(resolve, 500));
  const running = () => dbs.map(d => (d.hold && d.hold.exitCode === null && d.hold.signalCode === null ? 'running' : 'not-running'));
  s.eq('before the writes both databases are running', ['running', 'running'], running());
  /* A stand filler (not counted by the book) leaves a few asks of room over the reserve, so the reserve is what stops. */
  const filler = join(dir, 'filler');
  const grain = Math.max(65536, Math.round(q / 8) - (Math.round(q / 8) % 4096));
  let n = 0;
  for (;;) {
    const room = free() - RESERVE - 6 * q;
    if (room < 4096) break;
    writeFile(join(filler, `f${n++}.bin`), Math.min(room > 40 * q ? 20 * q : grain, room - (room % 4096)));
  }
  await ledger.pass(`node:${A1.installation}`, { ownBytes: 0 }, decideWith(limits));
  const freeBefore = free();
  measure('WADM', 'before-writes', ROOT, 'host', 'volume of the databases (host reserve scenario)');
  /* Both companies write heavy, in turn, one admitted piece each time, until each has been stopped. */
  const stopped: Record<string, { code: string | null; words: string | null; at: number; free: number }> = {};
  const written: Record<string, number> = { [A1.companyId]: 0, [B1.companyId]: 0 };
  const turns: { utc: string; who: string; asked: number; status: string; code: string | null; written: number; freeAfter: number }[] = [];
  for (let i = 0; i < 400 && Object.keys(stopped).length < 2; i++) {
    for (const d of dbs) {
      if (stopped[d.who.companyId]) continue;
      const { id, admission } = await ask(ledger, limits, d.who, 'heavy', q);
      let w = 0;
      if (id) {
        w = writeFile(join(d.path, '..', '..', 'work', `piece-${i}.bin`), q).logical;
        written[d.who.companyId] = (written[d.who.companyId] ?? 0) + w;
        await ledger.pass(`node:${d.who.installation}`, { ownBytes: folderBlocks(join(d.path, '..', '..', 'work')) }, decideWith(limits));
        await ledger.release(id);
      } else {
        const stop = admission.reasons.find(r => r.effect === 'stop');
        stopped[d.who.companyId] = { code: stop?.code ?? null, words: stop ? admissionWords(stop) : null, at: i, free: free() };
      }
      turns.push({ utc: utc(), who: d.who.companyId, asked: q, status: admission.status, code: admission.reasons.find(r => r.effect === 'stop')?.code ?? null, written: w, freeAfter: free() });
    }
  }
  for (const t of turns) row({ kind: 'operation', task: TASK, run_id: RUN_ID, scenario: 'WADM', ...t });
  for (const d of dbs) {
    const st = stopped[d.who.companyId];
    s.eq(`${d.who.companyId}: the heavy write is stopped by host_reserve`, 'host_reserve', st?.code ?? 'never stopped');
    row({ kind: 'signal', task: TASK, run_id: RUN_ID, scenario: 'WADM', utc: utc(), recipient: `company ${d.who.companyId}`, source: 'admissionWords(reason)', text: st?.words ?? null });
  }
  const freeStop = free();
  measure('WADM', 'at-stop', ROOT, 'host', 'volume of the databases (host reserve scenario)');
  s.check('the volume keeps its host reserve at the stop (free room at or over the reserve)', `>= ${RESERVE}`, freeStop, freeStop >= RESERVE);
  s.check('the writers did write before the stop (the test reached the reserve)', '> 0 bytes for both', written, (written[A1.companyId] ?? 0) > 0 && (written[B1.companyId] ?? 0) > 0);
  s.check('the room used by the writers is what the free room fell by (not dd past the book)', 'free fell by at least what was written', { freeBefore, freeStop, written: (written[A1.companyId] ?? 0) + (written[B1.companyId] ?? 0) }, freeBefore - freeStop >= 0.9 * ((written[A1.companyId] ?? 0) + (written[B1.companyId] ?? 0)));
  s.eq('at the stop both databases are running', ['running', 'running'], running());
  /* What the databases need after the stop: a small write of each must still succeed, which the reserve is for. */
  for (const d of dbs) {
    let err: string | null = null;
    try {
      execFileSync('python3', ['-I', '-c', 'import sqlite3,sys\nc=sqlite3.connect(sys.argv[1])\nc.execute("insert into t(v) values (?)",("after the stop",))\nc.commit()\nc.close()', d.path], { stdio: 'pipe' });
    } catch (e) {
      err = String((e as Error).message).slice(0, 200);
    }
    s.eq(`${d.who.companyId}: a small database write after the stop succeeds`, null, err);
    const chk = sqliteCheck(d.path);
    s.eq(`${d.who.companyId}: the database passes integrity_check and keeps its first row`, ['ok', 'synthetic row'], [chk.integrity, chk.row]);
  }
  s.eq('after the small writes both databases are still running', ['running', 'running'], running());
  /* Room under the reserve is the stand's to take: with the book's stop held, the next ask stays stopped. */
  const again = await ask(ledger, limits, A1, 'heavy', q);
  if (again.id) await ledger.release(again.id);
  s.eq('a new heavy ask of company-a right after is still stopped', 'stopped', again.admission.status);
  s.note('Admission here = the candidate library call as the node uses it (DiskLedger.allocate + admitWrite); the product call for the stand step is asked of the head of development. A database is a real sqlite file with a holder process; on the stand the databases are the product containers (docker inspect .State.Running and health).');
  for (const d of dbs) d.hold?.kill();
  rmSync(filler, { recursive: true, force: true });
  measure('WADM', 'after-release', ROOT, 'host', 'volume of the databases (host reserve scenario)');
  return s.end();
}

/* ---------- ROT / DRY / KEEP: five kinds, preview, cleaning, protection ---------- */
const sha = (path: string) => createHash('sha256').update(readFileSync(path)).digest('hex');
const age = (path: string, days: number) => {
  const at = new Date(Date.now() - days * DAY);
  const visit = (p: string) => {
    const st = lstatSync(p);
    if (st.isDirectory()) for (const name of readdirSync(p)) visit(join(p, name));
    if (!st.isSymbolicLink()) utimesSync(p, at, at);
  };
  visit(path);
};
const GIT_ENV = { ...process.env, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1' };
const git = (cwd: string, ...args: string[]) => execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false', ...args], { cwd, encoding: 'utf8', env: GIT_ENV }).trim();
/* A donor repository with a remote that has its one commit, then checkouts that borrow the donor's objects (Git alternates). */
const gitDonor = (top: string): { remote: string; donor: string } => {
  const remote = join(top, 'remote.git');
  const donor = join(top, 'donor');
  git(top, 'init', '-q', '--bare', remote);
  git(top, 'clone', '-q', remote, donor);
  writeFileSync(join(donor, 'README'), 'synthetic\n');
  git(donor, 'add', 'README');
  git(donor, 'commit', '-q', '-m', 'first');
  git(donor, 'push', '-q', 'origin', 'HEAD:refs/heads/main');
  return { remote, donor };
};
const gitCheckout = (top: string, path: string, dirty: boolean): void => {
  const { remote, donor } = { remote: join(top, 'remote.git'), donor: join(top, 'donor') };
  git(top, 'clone', '-q', '--reference', donor, remote, path);
  if (!dirty) return;
  /* a commit that no remote has, a staged change, a changed file and an untracked file */
  writeFileSync(join(path, 'local.txt'), 'unpushed commit\n');
  git(path, 'add', 'local.txt');
  git(path, 'commit', '-q', '-m', 'unpushed');
  writeFileSync(join(path, 'README'), 'changed, not staged\n');
  writeFileSync(join(path, 'staged.txt'), 'staged\n');
  git(path, 'add', 'staged.txt');
  writeFileSync(join(path, 'untracked.txt'), 'untracked\n');
};

type World = {
  areas: CleanupArea[]; entries: CleanupEntry[]; dir: string; a: string; b: string; ledgerDir: string;
  expect: Record<string, 'go' | string>; holder: ChildProcess | null; active: Set<string>;
};
function sqliteMake(path: string): void {
  execFileSync('python3', ['-I', '-c', 'import sqlite3,sys\nc=sqlite3.connect(sys.argv[1])\nc.execute("create table t(id integer primary key, v text)")\nc.execute("insert into t(v) values (?)",("synthetic row",))\nc.commit()\nc.close()', path]);
}
const sqliteCheck = (path: string): { integrity: string; row: string } => {
  const out = execFileSync('python3', ['-I', '-c', 'import sqlite3,sys\nc=sqlite3.connect("file:"+sys.argv[1]+"?mode=ro",uri=True)\nprint(c.execute("pragma integrity_check").fetchone()[0])\nprint(c.execute("select v from t where id=1").fetchone()[0])', path], { encoding: 'utf8' }).trim().split('\n');
  return { integrity: out[0] ?? '', row: out[1] ?? '' };
};

function buildWorld(id: string): World {
  const { dir, ledger: ledgerDir, a, b } = fresh(id);
  const areas: CleanupArea[] = [{ name: 'a', root: a }, { name: 'b', root: b }];
  const entries: CleanupEntry[] = [];
  const expect: World['expect'] = {};
  const add = (area: string, root: string, path: string, kind: CleanupEntry['kind'], bytes: number, days: number, expected: string, over: Partial<CleanupEntry> = {}) => {
    writeFile(join(root, path, 'data.bin'), bytes);
    age(join(root, path), days);
    entries.push({ area, path, kind, owner: `company-${area}`, ...over });
    expect[`${area}/${path}`] = expected;
  };
  const u = Math.max(MIB, Math.round(UNIT / 4));
  /* cache: reproducible from a synthetic source */
  add('a', a, 'cache/old', 'cache', u, 30, 'go');
  add('a', a, 'cache/new', 'cache', u, 0, 'not_due');
  /* temporary working copies: an old clean one, and a checkout with unpublished work and borrowed Git objects */
  mkdirSync(join(a, 'copies'), { recursive: true });
  gitDonor(join(a, 'copies'));
  gitCheckout(join(a, 'copies'), join(a, 'copies', 'old-clean'), false);
  writeFile(join(a, 'copies', 'old-clean', 'work.bin'), u);
  git(join(a, 'copies', 'old-clean'), 'add', 'work.bin');
  git(join(a, 'copies', 'old-clean'), 'commit', '-q', '-m', 'work');
  git(join(a, 'copies', 'old-clean'), 'push', '-q', 'origin', 'HEAD:refs/heads/old-clean');
  age(join(a, 'copies', 'old-clean'), 3);
  entries.push({ area: 'a', path: 'copies/old-clean', kind: 'temporaryCopy', owner: 'company-a' });
  expect['a/copies/old-clean'] = 'go';
  /* a temporary copy that is no Git repository: it stays, and the reason should say so plainly (#2415) */
  writeFile(join(a, 'copies', 'no-git', 'data.bin'), u);
  age(join(a, 'copies', 'no-git'), 3);
  entries.push({ area: 'a', path: 'copies/no-git', kind: 'temporaryCopy', owner: 'company-a' });
  expect['a/copies/no-git'] = 'no-git';
  gitCheckout(join(a, 'copies'), join(a, 'copies', 'unpushed'), true);
  age(join(a, 'copies', 'unpushed'), 3);
  entries.push({ area: 'a', path: 'copies/unpushed', kind: 'temporaryCopy', owner: 'company-a' });
  expect['a/copies/unpushed'] = 'uncommitted'; /* uncommitted and unpushed both hold; the plan names the strongest first */
  /* logs: an archived one, and one a process holds open */
  add('a', a, 'logs/archive-old', 'log', u, 30, 'go');
  add('a', a, 'logs/busy', 'log', u, 30, 'in_use');
  /* artifacts: an expired one, and one of an active job */
  add('a', a, 'artifacts/expired', 'artifact', u, 30, 'go');
  add('a', a, 'artifacts/active-job', 'artifact', u, 30, 'active_job');
  /* backups of one series: five of them, the three newest stay, a verified restore point and the only copy stay always */
  for (const [i, days] of [10, 20, 30, 40, 50].entries()) add('a', a, `backups/b${i}`, 'backup', Math.round(u / 2), days, i < 3 ? 'not_due' : 'go', { series: 'files' });
  add('a', a, 'backups/restore-point', 'backup', Math.round(u / 2), 90, 'restore_point', { restorePoint: true, series: 'files-rp' });
  add('a', a, 'backups/only-copy', 'backup', Math.round(u / 2), 90, 'only_copy', { onlyCopy: true, series: 'files-only' });
  /* the database, which never goes */
  mkdirSync(join(a, 'db'), { recursive: true });
  sqliteMake(join(a, 'db', 'main.sqlite'));
  age(join(a, 'db'), 90);
  entries.push({ area: 'a', path: 'db', kind: 'database', owner: 'company-a' });
  expect['a/db'] = 'database';
  /* company B: an old cache that goes and a marker that stays */
  add('b', b, 'cache/old', 'cache', u, 30, 'go');
  writeFileSync(join(b, 'marker.txt'), 'company-b marker\n');
  return { areas, entries, dir, a, b, ledgerDir, expect, holder: null, active: new Set([join(a, 'artifacts', 'active-job')]) };
}

/* Who holds which file open: the candidate's own reader of /proc, else (no lsof here) the same read of the user's own processes. */
async function holders(): Promise<{ path: string; pid: string; name: string }[] | null> {
  const own = await processPaths();
  if (own) {
    HOLDERS_SOURCE.v = 'candidate processPaths()';
    return own;
  }
  HOLDERS_SOURCE.v = 'bench: /proc/<pid>/fd of the own user';
  const found: { path: string; pid: string; name: string }[] = [];
  for (const pid of readdirSync('/proc').filter(x => /^\d+$/.test(x))) {
    try {
      for (const fd of readdirSync(`/proc/${pid}/fd`)) found.push({ path: readlinkSync(`/proc/${pid}/fd/${fd}`), pid, name: pid });
    } catch {
      /* Not ours to read, or gone. */
    }
  }
  return found;
}
const HOLDERS_SOURCE = { v: 'unset' };
const live = (w: World): CleanupLive => ({ holders, activeJobs: () => w.active, unpublished: gitGuard(agentGit(w.a, { user: null, home: null })!) });
const planOf = async (w: World, areas = new Set(['a', 'b'])): Promise<CleanupPlan> => planCleanup(await lookAt(w.areas, w.entries, live(w)), { now: Date.now(), areas });

/* A process that holds a file open, as a running operation does. */
function holdOpen(path: string): ChildProcess {
  return spawn('python3', ['-I', '-c', 'import sys,time\nf=open(sys.argv[1],"rb")\nprint("held",flush=True)\ntime.sleep(600)', path], { stdio: ['ignore', 'pipe', 'ignore'] });
}

function snapshot(root: string): string[] {
  const lines: string[] = [];
  const visit = (p: string) => {
    for (const name of readdirSync(p).sort()) {
      const full = join(p, name);
      const st = lstatSync(full);
      if (/\/\.git(\/modules\/.+)?\/index$/.test(full) || (/\/\.git$/.test(full) && st.isDirectory())) { if (st.isDirectory()) visit(full); continue; } /* git status refreshes the index; the candidate's fingerprint skips it too */
      lines.push(`${full.slice(root.length)} ${st.isDirectory() ? 'd' : st.size} ${st.ino} ${Math.floor(st.mtimeMs)}`);
      if (st.isDirectory()) visit(full);
    }
  };
  visit(root);
  return lines;
}
const changedLines = (x: string[], y: string[]) => [...x.filter(l => !y.includes(l)), ...y.filter(l => !x.includes(l))].slice(0, 6);

const protectedPaths = (w: World): Record<string, string> => ({
  database: join(w.a, 'db', 'main.sqlite'), 'only-copy': join(w.a, 'backups', 'only-copy', 'data.bin'), 'restore-point': join(w.a, 'backups', 'restore-point', 'data.bin'),
  'active-job': join(w.a, 'artifacts', 'active-job', 'data.bin'), 'newest-backup': join(w.a, 'backups', 'b0', 'data.bin'), 'company-b-marker': join(w.b, 'marker.txt'),
  'cache-new': join(w.a, 'cache', 'new', 'data.bin'),
});
const gitState = (path: string) => ({
  fsck: git(path, 'fsck', '--full', '--no-progress') === '' || true, head: git(path, 'rev-parse', 'HEAD'), headFile: git(path, 'show', 'HEAD:local.txt'), stagedDiff: createHash('sha256').update(git(path, 'diff', '--cached')).digest('hex'),
  worktreeFile: readFileSync(join(path, 'README'), 'utf8'), untracked: readFileSync(join(path, 'untracked.txt'), 'utf8'), alternates: readFileSync(join(path, '.git', 'objects', 'info', 'alternates'), 'utf8').trim().length > 0,
});
let BASELINE: string | null = null;
const baselineFile = (_w: World) => BASELINE ?? join(EVIDENCE, `baseline-${RUN_ID}.json`);
function takeBaseline(w: World): void {
  const sums = Object.fromEntries(Object.entries(protectedPaths(w)).map(([k, p]) => [k, sha(p)]));
  writeFileSync(baselineFile(w), JSON.stringify({ run_id: RUN_ID, world: w.dir, sums, sqlite: sqliteCheck(protectedPaths(w).database!), git: gitState(join(w.a, 'copies', 'unpushed')) }, null, 1));
}
function verifyKeep(s: Scenario, w: World, phase: string): void {
  const base = JSON.parse(readFileSync(baselineFile(w), 'utf8')) as { sums: Record<string, string>; sqlite: { integrity: string; row: string }; git: ReturnType<typeof gitState> };
  for (const [name, path] of Object.entries(protectedPaths(w))) s.eq(`${phase}: ${name} present, sha256 unchanged`, base.sums[name], existsSync(path) ? sha(path) : 'missing');
  s.eq(`${phase}: sqlite integrity_check and the original row`, base.sqlite, sqliteCheck(protectedPaths(w).database!));
  const now = gitState(join(w.a, 'copies', 'unpushed'));
  s.eq(`${phase}: git fsck, HEAD and its content, staged diff hash, worktree file, untracked file, alternates`, base.git, now);
  const objs = readFileSync(join(w.a, 'copies', 'unpushed', '.git', 'objects', 'info', 'alternates'), 'utf8').trim();
  s.check(`${phase}: the shared object database (donor) is still readable`, 'exists', objs, existsSync(objs));
}

async function rotation(): Promise<void> {
  const s = new Scenario('ROT');
  const d = new Scenario('DRY');
  const k = new Scenario('KEEP');
  const w = buildWorld('ROT');
  const hold = join(w.a, 'logs', 'busy', 'data.bin');
  w.holder = holdOpen(hold);
  await new Promise<void>(r => w.holder!.stdout!.once('data', () => r()));
  takeBaseline(w);
  const goPaths = Object.entries(w.expect).filter(([, v]) => v === 'go').map(([p]) => p);
  /* the five kinds: what was chosen, why, the expected logical and physical bytes, the ids */
  const preview = await planOf(w);
  measure('ROT', 'before-preview', ROOT, 'host', 'guest filesystem');
  const before = snapshot(w.dir);
  const preview2 = await planOf(w);
  s.eq('plan takes exactly the objects expected to go (kinds: cache, temporaryCopy, log, artifact, backup)', goPaths.sort(), preview.take.map(t => t.id).sort());
  const reasons = Object.fromEntries(preview.skips.map(sk => [sk.id, sk.reason]));
  for (const [p, expected] of Object.entries(w.expect)) {
    if (expected === 'go') continue;
    if (expected === 'no-git') {
      /* F3: it stays either way (checked below). Before #2415 the reason is the bare 'unreadable'; after it, it names the missing Git. */
      const got = reasons[p] ?? 'taken';
      s.check(`stays: ${p} (not taken)`, 'kept', got, got !== 'taken');
      s.check(`F3: the reason for ${p} names the missing Git ("no Git, cannot check"), not "unreadable" (after #2415)`, 'a reason that says there is no Git', got, got === 'unreadable' ? null : got !== 'taken');
      continue;
    }
    s.eq(`stays: ${p}`, expected, reasons[p] ?? 'taken');
  }
  d.eq('a second preview of the same state is the same plan', JSON.stringify(preview.take), JSON.stringify(preview2.take));
  const afterLines = snapshot(w.dir);
  d.eq('the preview changed no file, no inode, no time under the fixtures (git index excepted)', [], changedLines(before, afterLines));
  row({ kind: 'plan', task: TASK, run_id: RUN_ID, scenario: 'ROT', utc: utc(), plan: preview });
  d.eq('the preview changed no lease or book (the book file does not exist: the preview never touched it)', false, existsSync(join(w.ledgerDir, 'disk-ledger.json')));
  const expectedBlocks = freedBlocks(goPaths.map(p => join(p.startsWith('a/') ? w.a : w.b, p.slice(2))));
  d.eq('expected bytes of the plan equal the blocks of the objects that go (counted independently: an inode counts when every link of it goes)', expectedBlocks, preview.expectedBytes);
  const free0 = statfsSync(ROOT).bavail * statfsSync(ROOT).bsize;
  measure('DRY', 'before-cleaning', ROOT, 'host', 'guest filesystem');
  const first = await runCleanup(preview, { areas: w.areas, entries: w.entries, live: live(w), scope: 'dockerVm' });
  measure('DRY', 'after-cleaning', ROOT, 'host', 'guest filesystem');
  row({ kind: 'cleanup', task: TASK, run_id: RUN_ID, scenario: 'DRY', utc: utc(), result: first });
  d.eq('cleaning state', 'complete', first.state);
  d.eq('released ids equal the planned ids', preview.take.map(t => t.id).sort(), first.released.map(r => r.id).sort());
  d.eq('actual bytes equal the expected bytes of the plan', preview.expectedBytes, first.actualBytes);
  const free1 = statfsSync(ROOT).bavail * statfsSync(ROOT).bsize;
  d.check('the free room grew by about the bytes released (the filesystem may hold back journal and metadata)', `~${first.actualBytes}`, free1 - free0, BOUNDED ? Math.abs(free1 - free0 - first.actualBytes) <= Math.max(8 * MIB, first.actualBytes * 0.05) : null);
  for (const p of goPaths) s.eq(`gone from the area: ${p}`, false, existsSync(join(p.startsWith('a/') ? w.a : w.b, p.slice(2))));
  k.eq('after the cleaning: the busy log stays, the held file still opens', true, existsSync(hold));
  verifyKeep(k, w, 'after cleaning');
  /* the same cleaning again, with the file still held: nothing is taken twice */
  const again = await runCleanup(preview, { areas: w.areas, entries: w.entries, live: live(w), scope: 'dockerVm' });
  d.eq('the old plan run again takes nothing (all gone) and releases no byte', [0, 0], [again.actualBytes, again.released.length]);
  const second = await planOf(w);
  d.eq('a new plan on the unchanged set takes nothing (the held file and the guarded stay)', 0, second.take.length);
  d.eq('the busy file keeps its guard in the new plan', 'in_use', second.skips.find(sk => sk.id === 'a/logs/busy')?.reason);
  d.eq('the open file still exists and holds its blocks', true, existsSync(hold) && lstatSync(hold).blocks > 0);
  s.check('the process holding the file is alive and the file readable through it', 'alive', w.holder!.exitCode === null ? 'alive' : 'gone', w.holder!.exitCode === null);
  verifyKeep(k, w, 'after the repeat');
  /* the file freed by its holder, the policy lets it go: apart */
  w.holder!.kill('SIGKILL');
  await new Promise(r => setTimeout(r, 300));
  const freed = await planOf(w);
  d.eq('once the holder is gone the busy log is taken by a new plan', ['a/logs/busy'], freed.take.map(t => t.id));
  const last = await runCleanup(freed, { areas: w.areas, entries: w.entries, live: live(w), scope: 'dockerVm' });
  d.eq('and the cleaning of it releases its blocks, once', [1, true], [last.released.length, last.actualBytes > 0]);
  verifyKeep(k, w, 'after the freed file went');
  /* re-run of a previous cleaning that was cut off: nothing aside is left */
  s.check('nothing left in the aside folder after the cleanings', 'none', existsSync(join(w.a, '.hh-cleanup')) ? readdirSync(join(w.a, '.hh-cleanup')) : 'none', !existsSync(join(w.a, '.hh-cleanup')) || readdirSync(join(w.a, '.hh-cleanup')).length === 0);
  /* the cache comes back from its synthetic source */
  const reborn = join(w.a, 'cache', 'old', 'data.bin');
  writeFile(reborn, Math.max(MIB, Math.round(UNIT / 4)));
  s.eq('a cleaned cache is made again from its synthetic source, byte for byte', sha(join(w.a, 'cache', 'new', 'data.bin')), sha(reborn));
  s.note('The checks on the active job, the database, the only copy, the unpushed work and the shared Git objects are in KEEP; the process holding the file is a real child process, seen by the cleaning through /proc.');
  s.note('Per kind: cache old/new, temporaryCopy clean/unpushed, log archived/held, artifact expired/active job, backup older-than-the-three-newest/restore point/only copy.');
  s.note(`holders read by: ${HOLDERS_SOURCE.v}`);
  s.end();
  d.end();
  k.end();
}

/* ---------- SCOPE: what the accounting says of each company ---------- */
async function scope(): Promise<void> {
  const s = new Scenario('SCOPE');
  const { dir, a, b } = fresh('SCOPE');
  const u = Math.max(MIB, Math.round(UNIT / 4));
  writeFile(join(a, 'cache', 'x.bin'), u);
  writeFile(join(a, 'logs', 'y.bin'), u / 2);
  writeFile(join(b, 'cache', 'z.bin'), u * 2);
  writeFile(join(dir, 'store-shared.bin'), u);
  linkSync(join(dir, 'store-shared.bin'), join(a, 'shared.bin'));
  linkSync(join(dir, 'store-shared.bin'), join(b, 'shared.bin'));
  const objects: DiskObject[] = [];
  const own = (root: string, companyId: string) => {
    const visit = (p: string) => {
      for (const entry of readdirSync(p, { withFileTypes: true })) {
        const full = join(p, entry.name);
        if (entry.isDirectory()) visit(full);
        else {
          const st = lstatSync(full);
          objects.push({ dev: st.dev, ino: st.ino, bytes: st.blocks * 512, companyId, kind: full.includes('/logs/') ? 'log' : 'cache' });
        }
      }
    };
    visit(root);
  };
  own(a, 'company-a');
  own(b, 'company-b');
  const use = physicalUse(objects);
  const blocks = (path: string) => lstatSync(path).blocks * 512;
  const aOnly = blocks(join(a, 'cache', 'x.bin')) + blocks(join(a, 'logs', 'y.bin'));
  const bOnly = blocks(join(b, 'cache', 'z.bin'));
  const shared = blocks(join(a, 'shared.bin'));
  s.eq('the shared block is counted once, as shared, and in neither company', shared, use.sharedBytes);
  s.eq('company A: its own parts only', aOnly, use.byCompany.filter(p => p.companyId === 'company-a').reduce((sum, p) => sum + p.bytes, 0));
  s.eq('company B: its own parts only', bOnly, use.byCompany.filter(p => p.companyId === 'company-b').reduce((sum, p) => sum + p.bytes, 0));
  s.eq('total used = A + B + shared (each inode once)', aOnly + bOnly + shared, use.usedBytes);
  s.eq('none unattributed here', 0, use.unattributedBytes);
  const slice = (company: string) => JSON.stringify(use.byCompany.filter(p => p.companyId === company));
  s.eq("company A's slice names no company B part and none of its bytes", false, slice('company-a').includes('company-b') || slice('company-a').includes(String(bOnly)));
  s.check('detail an owner sees through the product (accounts, direct request of another company id, signals, mail)', 'own parts only; refused for another company', 'not run: needs the server, its database and two accounts; only the protocol accounting above is checked', null);
  s.end();
}

/* ---------- KEEP after an outside event (Docker restart): verifies a built world again ---------- */
async function keepVerify(): Promise<void> {
  const k = new Scenario(`KEEP-${process.env.BENCH_PHASE ?? 'again'}`);
  const base = readdirSync(EVIDENCE).filter(f => f.startsWith('baseline-')).sort().pop();
  if (!base) throw new Error('no baseline in the evidence folder');
  const meta = JSON.parse(readFileSync(join(EVIDENCE, base), 'utf8')) as { world: string };
  const w: World = { areas: [], entries: [], dir: meta.world, a: join(meta.world, 'company-a'), b: join(meta.world, 'company-b'), ledgerDir: '', expect: {}, holder: null, active: new Set() };
  BASELINE = join(EVIDENCE, base);
  verifyKeep(k, w, process.env.BENCH_PHASE ?? 'again');
  k.end();
}

/* The cleaning of the candidate leaves an object whose path has a folder on its way that another user can change (#2373): the
   fixtures' folders and all above them must be root's or ours, not writable by group or others (or sticky). */
function ancestorsSteady(path: string): { ok: boolean; bad: string[] } {
  const bad: string[] = [];
  for (let at = path; ; at = join(at, '..')) {
    const real = join(at);
    const st = lstatSync(real);
    if (!(st.isDirectory() && [0, process.geteuid?.() ?? -1].includes(st.uid) && ((st.mode & 0o022) === 0 || (st.mode & 0o1000) !== 0))) bad.push(`${real} uid=${st.uid} mode=${(st.mode & 0o7777).toString(8)}`);
    if (join(at, '..') === at) break;
  }
  return { ok: bad.length === 0, bad };
}

async function main(): Promise<void> {
  const which = process.argv[2] ?? 'all';
  if (which === 'par-worker') return parWorker(JSON.parse(process.argv[3]!));
  row({ kind: 'run', task: TASK, run_id: RUN_ID, utc: utc(), mode: MODE, candidate_sha: SHA, stand_id: STAND_ID, node: process.version, unit_bytes: UNIT, fs_total_bytes: FS_TOTAL, scaled_total_bytes: SCALE_TOTAL, host_reserve_bytes: RESERVE, scenario: which });
  const all = which === 'all';
  const steadyRoot = ancestorsSteady(ROOT);
  row({ kind: 'preflight', task: TASK, run_id: RUN_ID, utc: utc(), name: 'fixtures path steady for the cleaning (#2373)', ok: steadyRoot.ok, folders_that_are_not: steadyRoot.bad });
  if (!steadyRoot.ok) console.error(`PREFLIGHT: the cleaning will keep every object as no_right, the path to the fixtures is not steady: ${steadyRoot.bad.join('; ')}`);
  if (all || which === 'Q10') await budgetScenario('Q10', DISK_BUDGETS[0], [A1, A2], B1);
  if (all || which === 'Q20') await budgetScenario('Q20', DISK_BUDGETS[1], [B1], A1);
  if (all || which === 'PAR') {
    await parScenario('PAR', false);
    await parScenario('PAR-GAP', true);
  }
  if (all || which === 'RES') await reserveScenario();
  if (all || which === 'WADM') await writeAdmitScenario();
  if (all || which === 'ROT' || which === 'KEEP') await rotation();
  if (all || which === 'SCOPE') await scope();
  if (which === 'keep-verify') await keepVerify();
}

main().catch(err => {
  console.error(err);
  row({ kind: 'error', task: TASK, run_id: RUN_ID, utc: utc(), message: String(err?.stack ?? err).slice(0, 2000) });
  process.exit(1);
});
