#!/usr/bin/env node
/* stand-admit.mjs: drives the disk admission of a Hornhoof node inside its container until it refuses heavy work.

   For the bench of #2367 (#2371, #2372). It starts the node's own disk care (startDiskCare from the image's build) a second
   time, in a folder of its own on the node's data volume, under a name of its own in the machine's shared disk book. Then,
   step by step, it makes a pass, prints what admission says of a heavy check, and asks room for one heavy check of 2 GB, as a
   check asks it, keeping what it got, until admission refuses. With --write it fills the room it got: it writes the 2 GB into
   its folder and ends that write, as a heavy check does, so the disk really fills.

   Every step is one JSON line on stdout; what the disk care itself logs goes to stderr. Nothing names a company, a person, a
   machine, an address or a token.

   Exit code: 0 when heavy work was stopped with a reason admission names and words a check hears (refused by the book, held
   by the care's hold on checks, or waiting while reservations hold the budget), and the host's free space, as the updater
   measured it at each step, never fell below the host's reserve; 1 when it fell below, or a write ran out of space; 2 when
   nothing stopped heavy work, it stopped without a reason, or with --expect by another reason; 3 when the script could not
   start or the book did not take part; 4 when the host's free space was not measured, so the verdict cannot be made;
   128 + the signal's number when a signal ended it first.

   When it ends, by itself or on SIGTERM or SIGINT, it gives back every room it kept, removes the files it wrote and its
   folder, and makes one last pass so its holds leave the book. */

import { closeSync, existsSync, fsyncSync, mkdirSync, openSync, rmSync, statfsSync, unlinkSync, writeSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { constants } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const USAGE = `Usage: node stand-admit.mjs [options]

  --write               write the 2 GB of each room kept into the script's own folder, and end that write as a check does
  --steps N             ask room at most N times (default 40)
  --expect CODE         pass only when this reason stops heavy work: host_reserve, budget_exhausted or vm_threshold
  --reserve-wait S      give up a request that waits longer than S seconds for room others' reservations hold (default 30)
  --wait-host S         after a write, wait up to S seconds for the updater's next measure of the host (default 600 with
                        --write, else 0)
  --linger S            after the verdict, keep the rooms and writes S seconds before giving them back (default 0), so the
                        other installation's run meets them; a signal ends the wait and cleans up
  --disk-gb N           the free space heavy work needs on Docker's disk, exactly N decimal GB, for this script's care only
                        (default: the node's own line, HORNHOOF_DISK_SHARE and HORNHOOF_DISK_GB, else 10 % and at least 20)
  --write-bytes N       bytes written for each room kept (default: the room itself, 2 GB); smaller only for a dry run
  --app DIR             where the node's build is (default /app)
  --data DIR            the node's data volume, where the script makes its own folder (default HORNHOOF_DATA, else /data)
  --shared DIR          the machine's shared disk volume with its book (default HORNHOOF_DISK_DIR, else /disk)
  --help                this text`;

const EXPECTED = ['host_reserve', 'budget_exhausted', 'vm_threshold'];
const CHUNK = 64 * 1024 * 1024;

function options(argv) {
  const named = { steps: '40', 'reserve-wait': '30', app: '/app', data: process.env.HORNHOOF_DATA || '/data', shared: process.env.HORNHOOF_DISK_DIR || '/disk' };
  const flags = new Set();
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--help' || arg === '--write') { flags.add(arg.slice(2)); continue; }
    const name = /^--([a-z-]+)$/.exec(arg)?.[1];
    if (!name || !['steps', 'expect', 'reserve-wait', 'wait-host', 'linger', 'disk-gb', 'write-bytes', 'app', 'data', 'shared'].includes(name) || i + 1 >= argv.length) {
      throw new Error(`Unknown or incomplete option: ${arg}`);
    }
    named[name] = argv[++i];
  }
  const number = (name, fallback) => {
    const text = named[name] ?? fallback;
    if (text === undefined) return undefined;
    if (!/^\d+(\.\d+)?$/.test(String(text))) throw new Error(`--${name} takes a number, not ${text}`);
    return Number(text);
  };
  const write = flags.has('write');
  if (named.expect !== undefined && !EXPECTED.includes(named.expect)) throw new Error(`--expect takes one of ${EXPECTED.join(', ')}`);
  return {
    help: flags.has('help'), write, expect: named.expect ?? null,
    steps: number('steps'), reserveWaitMs: number('reserve-wait') * 1000,
    waitHostMs: number('wait-host', write ? '600' : '0') * 1000,
    lingerMs: number('linger', '0') * 1000, diskGb: number('disk-gb'), writeBytes: number('write-bytes'),
    app: resolve(named.app), data: resolve(named.data), shared: resolve(named.shared),
  };
}

const now = () => new Date().toISOString();
const say = line => process.stdout.write(`${JSON.stringify(line)}\n`);

/* The disk a folder is on, as the node reads its own: what a program can still fill. */
function diskOf(path) {
  const s = statfsSync(path);
  return { total: s.blocks * s.bsize, free: Math.min(s.bavail * s.bsize, s.blocks * s.bsize) };
}

/* What admission said of heavy work, as the step prints it. */
const admissionOf = heavy => heavy && {
  status: heavy.status,
  reasons: heavy.reasons.map(r => ({ code: r.code, effect: r.effect, actualBytes: r.actualBytes, thresholdBytes: r.thresholdBytes, resume: r.resume })),
};

/* Writes so many bytes into a new file, a chunk at a time, and makes them reach the disk; stops early when asked. */
function writeFile(path, bytes, stopped) {
  const chunk = Buffer.alloc(Math.min(CHUNK, bytes), 0x5a);
  const fd = openSync(path, 'wx', 0o600);
  try {
    for (let left = bytes; left > 0 && !stopped(); ) {
      const n = writeSync(fd, chunk, 0, Math.min(chunk.length, left));
      left -= n;
    }
    fsyncSync(fd);
  } finally {
    closeSync(fd);
  }
}

async function main() {
  let opts;
  try {
    opts = options(process.argv.slice(2));
  } catch (err) {
    process.stderr.write(`${err.message}\n${USAGE}\n`);
    return 3;
  }
  if (opts.help) { process.stdout.write(`${USAGE}\n`); return 0; }

  const dist = join(opts.app, 'apps', 'node', 'dist');
  if (!existsSync(join(dist, 'disk', 'care.js'))) { say({ event: 'error', at: now(), why: `No node build at ${dist}: give --app.` }); return 3; }
  if (!existsSync(opts.data)) { say({ event: 'error', at: now(), why: `No data volume at ${opts.data}: give --data.` }); return 3; }
  if (!existsSync(opts.shared)) { say({ event: 'error', at: now(), why: `No shared disk volume at ${opts.shared}: give --shared, or update the installation.` }); return 3; }
  const load = name => import(pathToFileURL(join(dist, name)).href);
  const [{ startDiskCare, CHECK_DISK_RESERVE_BYTES }, { CheckClient }, { setCheckClient }, { readHostDisk }, { DiskLedger }] = await Promise.all([
    load('disk/care.js'), load('check-client.js'), load('check-queue.js'), load('disk/host.js'), load('disk/ledger.js'),
  ]);

  /* A check client that sends nothing: the holds the care puts on checks reach it, and it says why it refuses a heavy check
     just as a check of the node hears it when it asks for a slot. */
  const client = new CheckClient(() => false);
  setCheckClient(client);

  const name = `stand-admit-${randomBytes(4).toString('hex')}`;
  const work = join(opts.data, name);
  if (dirname(work) !== opts.data || !basename(work).startsWith('stand-admit-')) throw new Error('The script folder must be its own.');
  const runs = join(work, 'runs');
  mkdirSync(runs, { recursive: true });
  mkdirSync(join(work, 'tmp'), { recursive: true });

  /* What the machine's book answered this script's last request for room: the admission of the 2 GB itself, read where the
     care asks the book, the code of the node unchanged. */
  let asked = null;
  const allocate = DiskLedger.prototype.allocate;
  DiskLedger.prototype.allocate = async function (ask, admit) {
    const got = await allocate.call(this, ask, admit);
    if (ask.installation === name) asked = got;
    return got;
  };

  const kept = [];
  const files = [];
  let written = 0, waiting = null, ended = null, lastWriteAt = 0, lowestHost = null;
  const stop = new AbortController();
  /* The first signal ends the steps and cleans up; a second one ends at once, and the book's leases free what is left in
     half an hour. */
  const ending = signal => {
    if (ended) process.exit(128 + constants.signals[signal]);
    ended = signal;
    stop.abort(new Error(`ended by ${signal}`));
  };
  process.on('SIGTERM', ending);
  process.on('SIGINT', ending);

  const env = { ...process.env, ...(opts.diskGb === undefined ? {} : { HORNHOOF_DISK_SHARE: '0', HORNHOOF_DISK_GB: String(Math.round(opts.diskGb)) }) };
  const care = startDiskCare({
    dir: work, shared: opts.shared, node: name, owner: { user: null, home: null }, env,
    /* While it keeps room, the script runs a check: what it wrote stays and counts as its own. */
    checking: () => kept.length > 0 || files.length > 0,
    log: line => {
      process.stderr.write(`${line}\n`);
      const why = /^A heavy check waits for room in the machine's disk budget: (.*)$/.exec(line)?.[1];
      if (why) waiting = why;
    },
    disk: () => diskOf(opts.data),
    tmp: join(work, 'tmp'),
    firstMs: 24 * 60 * 60_000,
  });

  /* The script's entries in the machine's book: rooms it keeps, and ended writes not measured yet. */
  const book = new DiskLedger({ dir: opts.shared });
  const ownHolds = async () => {
    const state = await book.read().catch(() => null);
    return state ? state.entries.filter(e => e.installation === name).length : null;
  };

  /* One pass and what it found: the host as the updater measured it, Docker's disk, the book, what the book answered the
     step's request (admission) and what it lets heavy work start now (machine), and the words a check hears. */
  let step = 0;
  const look = async (event, said = {}) => {
    await care.pass();
    const report = care.report(), machine = report?.machine, host = machine?.measures.host;
    if (host?.state === 'measured' && host.freeBytes !== null) lowestHost = Math.min(lowestHost ?? host.freeBytes, host.freeBytes);
    const line = {
      step, at: now(), event, ...(event === 'start' ? { pid: process.pid } : {}), kept: kept.length, ownHolds: await ownHolds(), writtenBytes: written,
      host: host && { freeBytes: host.freeBytes, totalBytes: host.totalBytes, state: host.state, measuredAt: host.measuredAt },
      hostReserveBytes: machine?.hostReserveBytes ?? null,
      dockerVm: report && { freeBytes: report.free, totalBytes: report.total, thresholdBytes: report.threshold },
      budget: machine?.budget ?? null,
      admission: said.admission === undefined ? null : admissionOf(said.admission),
      machine: admissionOf(machine?.admission.heavy) ?? null,
      reason: said.reason ?? null,
    };
    say(line);
    return line;
  };

  /* The updater's next measure of the host after the last write, so admission does not judge the next request on space the
     write already took. */
  const hostAfterWrite = async () => {
    if (!opts.write || !opts.waitHostMs || !lastWriteAt) return true;
    const until = Date.now() + opts.waitHostMs;
    while (Date.now() < until && !ended) {
      const host = readHostDisk(opts.shared, new Date());
      if (host.measuredAt && Date.parse(host.measuredAt) >= lastWriteAt) return true;
      await new Promise(done => setTimeout(done, 5_000));
    }
    return false;
  };

  /* One heavy check's request, as withCheckSlot makes it: room in the book first, which refuses when 2 GB do not fit even with
     nothing reserved, or waits while reservations hold the budget; then the slot, which the care's holds refuse. */
  const request = async () => {
    asked = null; waiting = null;
    const signal = AbortSignal.any([stop.signal, AbortSignal.timeout(opts.reserveWaitMs)]);
    let release;
    try {
      release = await care.reserve(signal);
    } catch (err) {
      if (ended) return { ended: true };
      const admission = asked?.admission;
      if (signal.aborted) return { event: 'waits', admission, reason: waiting };
      return { event: 'refused', admission, reason: err instanceof Error ? err.message : String(err) };
    }
    const held = client.refused();
    if (held) { release(); return { event: 'held', admission: asked?.admission, reason: held }; }
    if (!asked?.id) { release(); return { event: 'not_booked', admission: asked?.admission, reason: null }; }
    return { event: 'kept', admission: asked.admission, release };
  };

  let verdict = { code: 2, why: 'No refusal came.' }, last = null;
  try {
    last = await look('start', { reason: client.refused() });
    for (step = 1; step <= opts.steps && !ended; step++) {
      const got = await request();
      if (got.ended) break;
      if (got.event !== 'kept') { last = await look(got.event, got); break; }
      kept.push(got.release);
      if (!opts.write) { last = await look('kept', got); continue; }
      const file = join(runs, `write-${step}.bin`);
      files.push(file);
      try {
        writeFile(file, opts.writeBytes ?? CHECK_DISK_RESERVE_BYTES, () => ended);
      } catch (err) {
        say({ step, at: now(), event: 'write_failed', why: err instanceof Error ? err.message : String(err), dockerVm: diskOf(opts.data) });
        verdict = { code: 1, why: 'A write ran out of space before admission refused it.' };
        last = null;
        break;
      }
      written += opts.writeBytes ?? CHECK_DISK_RESERVE_BYTES;
      lastWriteAt = Date.now();
      /* The write ended, as a heavy check ends: its room stays in the book until a pass measures what it wrote. */
      kept.pop()();
      const measuredAfter = await hostAfterWrite();
      last = await look('wrote', got);
      if (!measuredAfter) say({ step, at: now(), event: 'host_not_measured_again', waitedMs: opts.waitHostMs });
    }
  } catch (err) {
    say({ step, at: now(), event: 'error', why: err instanceof Error ? err.message : String(err) });
    verdict = { code: 3, why: 'The steps stopped on an error.' };
    last = null;
  } finally {
    DiskLedger.prototype.allocate = allocate;
  }

  if (ended) verdict = { code: 128 + constants.signals[ended], why: `Ended by ${ended} before heavy work stopped: no verdict.` };
  else if (last) verdict = judge(last, lowestHost, opts.expect, verdict);
  if (opts.lingerMs && !ended) {
    say({ event: 'linger', at: now(), exitCode: verdict.code, kept: kept.length, writtenBytes: written, forMs: opts.lingerMs });
    await new Promise(done => {
      const timer = setTimeout(done, opts.lingerMs);
      stop.signal.addEventListener('abort', () => { clearTimeout(timer); done(); }, { once: true });
    });
  }
  await cleanUp({ kept, files, care, work, name, book });
  say({ event: 'end', at: now(), exitCode: verdict.code, verdict: verdict.why, kept: 0, writtenBytes: written, lowestHostFreeBytes: lowestHost });
  return verdict.code;
}

const STOPPED = new Set(['refused', 'held', 'waits']);

/* What the bench asks: heavy work stopped with a reason admission names and words a check hears, and the host's free space,
   as the updater measured it at each step, never under its reserve. A check that waits while reservations hold the budget
   counts as stopped: it starts nothing until room comes back. */
function judge(last, lowestHost, expect, fallback) {
  const reserve = last.hostReserveBytes;
  if (lowestHost !== null && reserve !== null && lowestHost < reserve) return { code: 1, why: `The host's free space fell below its reserve: ${lowestHost} of ${reserve} bytes.` };
  if (!STOPPED.has(last.event)) return last.event === 'not_booked' ? { code: 3, why: 'The machine\'s book did not take the request: no shared book, or the node had no report.' } : fallback;
  const admission = last.event === 'held' ? last.machine : last.admission;
  const stops = admission?.reasons.filter(r => r.effect === 'stop') ?? [];
  if (admission?.status !== 'stopped' || !stops.length || !last.reason) return { code: 2, why: `Stopped (${last.event}) without a reason admission names, or without words for the check.` };
  if (expect && !stops.some(r => r.code === expect)) return { code: 2, why: `Heavy work ${last.event} by ${stops.map(r => r.code).join(', ')}, not by ${expect} as expected.` };
  if (last.host?.state !== 'measured' || lowestHost === null || reserve === null) return { code: 4, why: 'Stopped, but the host\'s free space was not measured, so it cannot be told whether it stayed above the reserve.' };
  return { code: 0, why: `Heavy work ${last.event} by ${stops.map(r => r.code).join(', ')}; the host's free space was at least ${lowestHost} bytes at every step, not below its reserve of ${reserve}.` };
}

/* Gives back every room kept, removes what was written, and makes one last pass, so its holds leave the machine's book and
   its own folders count nothing; then its folder goes. */
async function cleanUp({ kept, files, care, work, name, book }) {
  for (const release of kept.splice(0)) release();
  for (let i = 0; i < 50; i++) {
    const state = await book.read().catch(() => null);
    if (!state || !state.entries.some(e => e.installation === name && !e.doneAt)) break;
    await new Promise(done => setTimeout(done, 200));
  }
  for (const file of files.splice(0)) {
    try { unlinkSync(file); } catch { /* Gone already. */ }
  }
  await care.pass().catch(() => {});
  care.stop();
  rmSync(work, { recursive: true, force: true });
}

main().then(code => { process.exitCode = code; }, err => {
  process.stderr.write(`${err instanceof Error ? err.stack : String(err)}\n`);
  process.exitCode = 3;
});
