import { spawn } from 'node:child_process';
import { lstatSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { ServerResponse } from 'node:http';
import type { Readable } from 'node:stream';
import { z } from 'zod';
import type { JobUser } from './isolation.js';
import { SlotFreed } from './check-client.js';
import { holdSlot, joinSlot } from './check-holders.js';
import { checkQueueOffline, currentCheckLease, freeCheckLease, reuseCheckLease, suspendCheckSlots, withCheckSlot } from './check-queue.js';
import { assertCheckGroup, checkGroupMembers, checkGroupProcess, cleanCheckGroup, signalCheckGroup, type CheckGroup } from './check-group.js';
import { lightCheck } from './check-weight.js';
import { trackCheckProcess } from './check-processes.js';
import { refusalText, type AgentCommandVerdict, type CommandInput } from './command-guard.js';
import type { WarmPiece } from './warm-services.js';

export type CheckCommandGuard = (key: string, input: Pick<CommandInput, 'command' | 'cwd'>) => Promise<AgentCommandVerdict>;

const Word = z.string().max(100_000).refine(value => !value.includes('\0'));
const Command = z.object({ command: z.array(Word).min(1).max(1000), cwd: Word, env: z.record(z.string().regex(/^[^=\0]+$/), Word), lease: z.uuid().optional(), wait: z.literal(true).optional(), group: z.object({ pid: z.number().int().positive().safe(), started: z.string().regex(/^[0-9]{1,30}$/) }).optional() });
type Command = z.infer<typeof Command>;
let user: JobUser | null = null;
let commandGuard: CheckCommandGuard | undefined;
/* The warm test services of the machine, of which a check gets a piece with its slot when its repository says it needs one (#2091). */
export type WarmPieces = { pieceFor(cwd: string, command: readonly string[], owner: string, signal: AbortSignal): Promise<WarmPiece | null> };
let warm: WarmPieces | undefined;

export function configureCheckCommands(owner: JobUser | null, guard?: CheckCommandGuard, services?: WarmPieces): void { user = owner; commandGuard = guard; warm = services; }

async function commandPolicy(key: string, input: Command): Promise<AgentCommandVerdict> {
  try {
    if (commandGuard) return await commandGuard(key, input);
  } catch { /* Policy failure cannot authorize a command or disclose its diagnostics. */ }
  return { allow: false, code: 'command_guard_unavailable', category: 'command_context' };
}

const MARKER = '#!/bin/sh\n# Hornhoof machine check command.\n';

/* hh-check runs a command under a machine check slot. On Linux, the node next to it comes first on an agent's PATH, so npx and npm
   scripts start node through it too: an agent's own TypeScript, Vitest, ESLint, Jest or Playwright waits there for a slot,
   like for a lock, and then runs in the agent's shell; whatever else node runs goes on at once. */
export function installCheckCommand(dir: string, cli = fileURLToPath(new URL('./check-command.js', import.meta.url)), platform: NodeJS.Platform = process.platform): void {
  const bin = join(dir, 'tools', 'bin');
  mkdirSync(bin, { recursive: true });
  const quote = (value: string) => `'${value.replaceAll("'", "'\\''")}'`, node = quote(process.execPath), target = quote(cli);
  install(join(bin, 'hh-check'), `exec ${node} ${target} "$@"\n`);
  /* Exact process birth identity for node-owned cleanup is implemented on Linux. Other platforms keep direct node. */
  if (platform !== 'linux') return;
  install(join(bin, 'node'), [
    'case "${HH_BRIDGE:+agent}${HH_CHECK_SLOT:+held}:$1" in',
    `  agent:*/tsc|agent:*/vitest|agent:*/vitest.mjs|agent:*/eslint|agent:*/eslint.js|agent:*/jest|agent:*/jest.js|agent:*/playwright) exec ${node} ${target} --wait -- ${node} "$@" ;;`,
    'esac',
    `exec ${node} "$@"\n`,
  ].join('\n'));
}

function install(path: string, body: string): void {
  const script = MARKER + body, existing = lstatSync(path, { throwIfNoEntry: false });
  if (existing) {
    if (!existing.isFile()) throw new Error(`The ${basename(path)} command path is already occupied.`);
    const previous = readFileSync(path, 'utf8');
    if (previous === script) return;
    if (!previous.startsWith(MARKER)) throw new Error(`The ${basename(path)} command path is already occupied.`);
  }
  writeFileSync(path, script, { mode: 0o755 });
}

/* hh-check reads this stream with Node's own fetch, which ends a body that stays silent for 300 s with the bare word
   "terminated". A command may wait for its slot, or run under it in the agent's shell, far longer with nothing to say,
   so the stream says it is alive well within that. */
export const ALIVE_MS = 30_000;

function send(res: ServerResponse, frame: object): boolean {
  return !res.destroyed && !res.writableEnded && res.write(`${JSON.stringify(frame)}\n`);
}

async function assertCommandPolicy(key: string, input: Command, signal: AbortSignal): Promise<AgentCommandVerdict> {
  signal.throwIfAborted();
  const verdict = await commandPolicy(key, input);
  signal.throwIfAborted();
  if (!verdict.allow) throw new Error(refusalText(verdict));
  return verdict;
}

/* What a check weighs on the machine's disk budget (#2374): light, which keeps no room and which a spent budget does not hold
   back, only for test files the agent names or a screenshot; a build, an install, a run of types, style, coverage or
   mutations, a whole suite or a program the guard cannot read is heavy. */
const weightOf = (verdict: AgentCommandVerdict): 'light' | 'heavy' => (verdict.allow && (verdict.kind === 'test_files' || verdict.kind === 'lightweight_screenshot') ? 'light' : 'heavy');

const STOP = 'The machine check slot ended.';
/* Why the slot of a command ended, in its words: the reason the node freed it for, as its processes are gone or rest (#2450). */
const stopWords = (reason: unknown): string => (reason instanceof SlotFreed ? reason.message : STOP);

type SlotWatch = { forget(): void; block(reason: string | null): void };
/* A group no watch frees: the stop of one that will not end refuses new checks, with why, until it is gone. */
const unwatched = (group: CheckGroup): SlotWatch => ({ forget: () => {}, block: reason => suspendCheckSlots(group.pid, reason) });

/* Watches the slot a command took for itself, freed once the processes of its group, and of the commands that run in it,
   are gone or rest (#2450); after that, the stop of a group that will not end refuses new checks no more. A command in
   another's slot works for that slot: its group joins the owner's watch. */
function watchSlot(own: boolean, group: CheckGroup): SlotWatch {
  const lease = currentCheckLease();
  const refuse = unwatched(group).block;
  if (!lease) return unwatched(group);
  if (!own) return { forget: joinSlot(lease, group), block: refuse };
  let freed = false;
  const forget = holdSlot(lease, group, why => {
    freed = true;
    freeCheckLease(lease, why);
    refuse(null);
  });
  return { forget, block: reason => { if (!freed || reason === null) refuse(reason); } };
}

/* The waiting groups that hold a slot now, by their leader's PID, with the lease and the agent whose it is (#2063). A check
   started from inside one of them, as a script's own tsc that lost HH_CHECK_SLOT on the way, runs in that slot: in line it
   would wait forever for the slot its own ancestor holds. */
const holding = new Map<number, { lease: string; key: string }>();

/* How far up a caller's parents the node looks for a held group: well past any real nesting of scripts. */
const ANCESTRY = 64;

/* The lease of the slot a caller already runs in: one held by the agent's own waiting group that the caller, or one of its
   parents, belongs to by process group or session. None for a caller outside every held group. */
async function enclosingLease(key: string, caller: number | undefined): Promise<string | undefined> {
  for (let pid = caller, depth = 0; pid && pid > 1 && depth < ANCESTRY; depth++) {
    const found = await checkGroupProcess(pid).catch(() => null);
    if (!found) return undefined;
    const held = holdingOf(key, found.group) ?? holdingOf(key, found.session);
    if (held) return held;
    pid = found.parent;
  }
  return undefined;
}

const holdingOf = (key: string, group: number): string | undefined => {
  const entry = holding.get(group);
  return entry?.key === key ? entry.lease : undefined;
};

/* The pieces a check gets as its slot starts, its own: a check nested in a slot gets others, which go as it ends, so no
   check's pieces go while it runs (#2242). */
async function slotPieces(lease: string | undefined, input: Command, signal: AbortSignal): Promise<{ env?: Record<string, string>; drop(): Promise<void> }> {
  const piece = lease && warm ? await warm.pieceFor(input.cwd, input.command, lease, signal) : null;
  return piece ?? { drop: async () => {} };
}

/* The caller owns execution; the node owns cleanup. Closing a request is not evidence that its detached group ended. */
const held = (res: ServerResponse, group: CheckGroup, uid: number, key: string, input: Command, own: boolean) => async (signal: AbortSignal): Promise<boolean> => {
  const lease = currentCheckLease();
  if (lease) holding.set(group.pid, { lease, key });
  let watched = unwatched(group);
  let stop: (() => void) | undefined;
  let pieces: Awaited<ReturnType<typeof slotPieces>> | undefined;
  try {
    pieces = await slotPieces(lease, input, signal);
    /* Watched once what it runs in is ready: a first build of a warm service may take minutes, while the group only waits. */
    watched = watchSlot(own, group);
    const { env } = pieces;
    await new Promise<void>(resolve => {
      stop = () => { send(res, { type: 'stop', message: stopWords(signal.reason) }); resolve(); };
      res.once('close', resolve);
      signal.addEventListener('abort', stop, { once: true });
      if (res.destroyed || signal.aborted) resolve();
      else send(res, { type: 'slot', lease, ...(env ? { env } : {}) });
    });
  } finally {
    if (holding.get(group.pid)?.lease === lease) holding.delete(group.pid);
    if (stop) signal.removeEventListener('abort', stop);
    try {
      await cleanCheckGroup(group, uid, { list: checkGroupMembers, kill: (_pid, value) => signalCheckGroup(group, uid, user?.gid ?? process.getgid!(), value), block: watched.block });
      /* After the group: what the check ran has let go of its piece. A piece that will not drop goes at the next sweep. */
      await pieces?.drop().catch(() => {});
    } finally { watched.forget(); }
  }
  return true;
};

/* jobId: the step of the tools Hornhoof opened for a command with no turn running, whose slot it is. */
async function admitCommand(key: string, input: Command, weight: 'light' | 'heavy', signal: AbortSignal, res: ServerResponse, jobId: string | undefined, callerPid: number | undefined): Promise<boolean> {
  const lease = input.lease ?? await enclosingLease(key, callerPid);
  const run = input.wait ? held(res, input.group!, user?.uid ?? process.getuid!(), key, input, !lease) : (slotSignal: AbortSignal) => runCommand(key, input, slotSignal, res, !lease);
  if (lease) return reuseCheckLease(lease, key, signal, run);
  return withCheckSlot(run, { agentId: key, ...(jobId ? { jobId } : {}), label: basename(input.command[0]).slice(0, 100), light: lightCheck(input.command), weight, signal, onPosition: position => { send(res, { type: 'queued', position }); } });
}

function assertCommandUser(): void {
  if ((user?.uid ?? process.getuid?.()) === 0) throw new Error('Check commands require an agent user.');
}

function parseCommand(body: Buffer): Command {
  const input = Command.parse(JSON.parse(body.toString('utf8')));
  if (!input.command[0]) throw new Error('A check command needs a program.');
  return input;
}

/* True when the command ran to its end with code 0. */
export async function serveCheckCommand(key: string, body: Buffer, signal: AbortSignal, res: ServerResponse, jobId?: string, callerPid?: number): Promise<boolean> {
  assertCommandUser();
  const input = parseCommand(body);
  res.writeHead(200, { 'content-type': 'application/x-ndjson' });
  const alive = setInterval(() => send(res, { type: 'alive' }), ALIVE_MS);
  try {
    /* One that only waits runs in the agent's shell as it would with no queue, whatever it is. */
    if (input.wait && checkQueueOffline()) { send(res, { type: 'unavailable' }); return false; }
    let verdict: AgentCommandVerdict;
    if (input.wait) {
      if (!input.group) throw new Error('A waiting check must register its process group.');
      await assertCheckGroup(input.group, user?.uid ?? process.getuid!(), callerPid);
      /* One that only waits is not held to the guard, which still says what it weighs. */
      verdict = await commandPolicy(key, input);
    } else verdict = await assertCommandPolicy(key, input, signal);
    return await admitCommand(key, input, weightOf(verdict), signal, res, jobId, callerPid);
  } catch (error) {
    send(res, { type: 'error', message: error instanceof Error ? error.message : 'Check command stopped.' });
    return false;
  } finally { clearInterval(alive); res.end(); }
}

function output(stream: Readable, type: string, res: ServerResponse): void {
  stream.on('data', (chunk: Buffer) => {
    if (!send(res, { type, data: chunk.toString('base64') }) && !res.destroyed) {
      stream.pause(); res.once('drain', () => stream.resume());
    }
  });
}

function killCommandGroup(pid: number | undefined, signal: NodeJS.Signals): void {
  try { if (pid) process.kill(-pid, signal); } catch { /* Already gone. */ }
}

async function runCommand(key: string, input: Command, signal: AbortSignal, res: ServerResponse, own: boolean): Promise<boolean> {
  signal.throwIfAborted();
  const pieces = await slotPieces(currentCheckLease(), input, signal);
  try { return await runWith(key, { ...input, env: { ...input.env, ...pieces.env } }, signal, res, own); }
  finally { await pieces.drop().catch(() => {}); }
}

/* Watches the slot a command took for itself by the group it runs in, once the node knows that group's birth (#2450); a
   command in another's slot joins the owner's watch, as it works for that slot. */
function watchChild(own: boolean, pid: number | undefined): () => void {
  let forget = () => {}, done = false;
  const lease = currentCheckLease();
  if (lease && pid) {
    void checkGroupProcess(pid).then(found => {
      if (!found || done) return;
      const group = { pid, started: found.started };
      forget = own ? holdSlot(lease, group, why => freeCheckLease(lease, why)) : joinSlot(lease, group);
    }, () => {});
  }
  return () => { done = true; forget(); };
}

async function runWith(key: string, input: Command, signal: AbortSignal, res: ServerResponse, own: boolean): Promise<boolean> {
  /* The shell changes directory after dropping privileges. The node never opens an agent's cwd as root. */
  const child = spawn('/bin/bash', ['-c', 'cd -- "$1" || exit; shift; exec "$@"', 'hh-check', input.cwd, ...input.command], {
    uid: user?.uid, gid: user?.gid, env: { ...input.env, ...(currentCheckLease() ? { HH_CHECK_SLOT: currentCheckLease() } : {}) }, detached: true, stdio: ['ignore', 'pipe', 'pipe'],
  });
  output(child.stdout, 'stdout', res); output(child.stderr, 'stderr', res);
  const forget = trackCheckProcess(key, child.pid), unwatch = watchChild(own, child.pid);
  try { return await new Promise<boolean>((resolve, reject) => {
    let killing: NodeJS.Timeout | undefined;
    const kill = (value: NodeJS.Signals) => killCommandGroup(child.pid, value);
    const abort = () => {
      if (signal.reason instanceof SlotFreed) send(res, { type: 'stderr', data: Buffer.from(`${signal.reason.message}\n`).toString('base64') });
      kill('SIGTERM'); killing ??= setTimeout(() => kill('SIGKILL'), 5000);
    };
    signal.addEventListener('abort', abort, { once: true });
    child.once('error', reject);
    /* End descendants before waiting for the pipes they inherited to close. */
    child.once('exit', () => kill('SIGKILL'));
    child.once('close', (code, exitSignal) => {
      signal.removeEventListener('abort', abort);
      if (killing) clearTimeout(killing);
      /* A child may have left a compiler in its process group after exiting. */
      kill('SIGKILL');
      send(res, { type: 'exit', code, signal: exitSignal }); resolve(code === 0);
    });
    if (signal.aborted) abort();
  }); } finally { forget(); unwatch(); }
}
