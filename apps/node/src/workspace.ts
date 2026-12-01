import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import type { Readable } from 'node:stream';
import { repoFolder, type ExternalGitOutcome, type Workspace } from '@hornhoof/protocol';
import { cloneShared, keepShared, type SharedObjects } from './git-objects.js';
import type { JobUser } from './isolation.js';
import { signalProcessGroup } from './process-group.js';
import { secretPrefixLength } from './redact.js';

type Repo = NonNullable<Workspace['repo']>;

/* In the node's image: prints the token from HH_GIT_PASSWORD when git asks for a password. The token never sits in a
   command line, an address or the clone's settings. The name has no KEY, SECRET or TOKEN in it, so Codex passes it on. */
export const ASKPASS = '/app/git-askpass';
/* How long a git command that prepares nothing may run. */
const GIT_TIMEOUT_MS = 5 * 60_000;
/* How long a command that prepares a repository may print nothing before it counts as hung. */
export const GIT_SILENCE_MS = 10 * 60_000;
/* How long a stopped git has to take away what it half made, before it is killed. */
const GIT_LEAVE_MS = 60_000;
const OUTPUT_MAX = 1 << 20;
const STDERR_MAX = 8192;

/* signal: calls the command off. watched: the command prepares a repository and reports its progress, so it may run as long
   as it goes on: it has no time limit and stops only when it prints nothing for GIT_SILENCE_MS, or by its signal. */
export type GitOptions = { cwd: string; env: NodeJS.ProcessEnv; user: JobUser | null; signal?: AbortSignal; watched?: boolean };
export type Git = (args: string[], opts: GitOptions) => Promise<string>;

/* A git process: what it prints, how it ends, and the way to signal it with every process it started. */
export type GitProcess = {
  stdout: Readable;
  stderr: Readable;
  signal(name: NodeJS.Signals): void;
  ended: Promise<{ code: number | null; signal: NodeJS.Signals | null; error?: Error }>;
};

type ChildOutcome = Extract<ExternalGitOutcome, { kind: 'child' }>;

/* Git credentials are known values, including short passwords. Hold a possible
   prefix across chunks and mask it before a bounded stderr tail discards data. */
export class GitCredentialMask {
  private held = '';
  private readonly forms: string[];
  private readonly pattern: RegExp | null;

  constructor(secrets: string[]) {
    this.forms = [...new Set(secrets.filter(Boolean).flatMap(value => [value, Buffer.from(value).toString('base64'), Buffer.from(value).toString('base64url')]).flatMap(value => [value, value.replace(/=+$/, '')]))].filter(Boolean).sort((a, b) => b.length - a.length);
    this.pattern = this.forms.length ? new RegExp(this.forms.map(value => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|'), 'g') : null;
  }

  push(chunk: string): string {
    const combined = this.held + chunk;
    const text = this.pattern ? combined.replace(this.pattern, '[hidden]') : combined;
    const keep = secretPrefixLength(text, this.forms);
    this.held = text.slice(text.length - keep);
    return text.slice(0, text.length - keep);
  }

  flush(): string {
    const text = this.held ? '[hidden]' : '';
    this.held = '';
    return text;
  }
}

/* Evidence from an owned preparation child, not a retry decision or proof that
   the whole check slot and cache have settled. The runner supplies that receipt. */
export class GitPreparationError extends Error {
  constructor(readonly outcome: ChildOutcome, readonly network: boolean, action: string, ending = endingOf(outcome)) {
    super(`Git ${action} preparation failed${ending ? ` (${ending})` : ''}: ${outcome.stderr || outcome.osCode || 'git printed nothing.'}`);
    this.name = 'GitPreparationError';
  }
}

/* How a git process ended, as far as its outcome says. */
function endingOf({ exitCode, signal }: ChildOutcome, after = ''): string {
  if (signal) return `killed by ${signal}${after}, no exit code`;
  return exitCode === null ? '' : `exit code ${exitCode}${after}`;
}

/* ending: how the process ended, in words, where the node knows more than the outcome says, such as how long it ran. */
export function gitPreparationFailure(outcome: ChildOutcome, network: boolean, secrets: string[], action = 'command', ending?: string): GitPreparationError {
  const mask = new GitCredentialMask(secrets);
  const text = (mask.push(outcome.stderr) + mask.flush()).replace(/(https?:\/\/)[^\s/@]+@/gi, '$1[hidden]@').trim();
  return new GitPreparationError({ ...outcome, stderr: text.slice(-STDERR_MAX), stderrTruncated: outcome.stderrTruncated || text.length > STDERR_MAX }, network, action, ending);
}

const took = (ms: number) => {
  const s = Math.floor(ms / 1000);
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min${s % 60 ? ` ${s % 60} s` : ''}`;
};

/* The command git was asked for, past its own flags and settings. */
const actionOf = (args: string[]) => args.find((arg, i) => !arg.startsWith('-') && !['-c', '-C'].includes(args[i - 1] ?? '')) ?? 'command';

/* Progress writes one line over and over: only what it says last stays. */
const lastProgress = (text: string) => text.replace(/[^\r\n]*\r(?=[^\n])/g, '');

/* Why the node stopped a git process itself. */
type Stopped = 'silent' | 'slow' | 'called off' | 'too much output';

function stoppedEnding(why: Stopped, after: string): string {
  if (why === 'silent') return `no output for ${took(GIT_SILENCE_MS)}, so it was stopped by SIGTERM${after}`;
  if (why === 'slow') return `stopped by SIGTERM at its ${took(GIT_TIMEOUT_MS)} limit`;
  if (why === 'called off') return `called off, stopped by SIGTERM${after}`;
  return `printed more than the node reads, so it was stopped by SIGTERM${after}`;
}

/* git runs in a process group of its own, so a stop reaches the helpers it starts to reach a repository too. */
function startGit(args: string[], { cwd, env, user }: GitOptions): GitProcess {
  const child = spawn('/usr/bin/git', args, { cwd, env, uid: user?.uid, gid: user?.gid, detached: true, stdio: ['ignore', 'pipe', 'pipe'] });
  let error: Error | undefined;
  return {
    stdout: child.stdout,
    stderr: child.stderr,
    signal: name => {
      if (child.pid === undefined) return;
      try {
        signalProcessGroup(child.pid, name);
      } catch {
        /* A node that may not signal the whole group signals git itself; a failure there ends the process as an error. */
        child.kill(name);
      }
    },
    ended: new Promise(done => {
      child.once('error', err => { error = err; });
      child.once('close', (code, signal) => done({ code: code !== null && code >= 0 ? code : null, signal, error }));
    }),
  };
}

/* What a git process prints: its output whole, up to what the node reads, and the end of what it says on stderr, the token
   hidden and a line of progress as it last stood. */
function printout(secret: string) {
  const mask = new GitCredentialMask([secret]);
  const out: Buffer[] = [];
  let size = 0, stderr = '', stderrTruncated = false;
  const keep = (text: string) => {
    const all = lastProgress(stderr + text);
    stderrTruncated ||= all.length > STDERR_MAX;
    stderr = all.slice(-STDERR_MAX);
  };
  return {
    /* False once there is more than the node reads. */
    output(chunk: Buffer): boolean {
      size += chunk.length;
      if (size > OUTPUT_MAX) return false;
      out.push(chunk);
      return true;
    },
    said: (text: string) => keep(mask.push(text)),
    whole: () => Buffer.concat(out).toString('utf8').trim(),
    rest() {
      keep(mask.flush());
      return { stderr, stderrTruncated };
    },
  };
}

/* The way the node stops a git process: it asks git to leave, and kills what has not left. end: says why it stopped git, if
   it did, and takes what git started and did not take with it. */
function stopper(child: GitProcess) {
  let stopped: Stopped | null = null;
  let leave: NodeJS.Timeout | undefined;
  return {
    stop(why: Stopped): void {
      if (stopped) return;
      stopped = why;
      child.signal('SIGTERM');
      leave = setTimeout(() => child.signal('SIGKILL'), GIT_LEAVE_MS);
    },
    end(): Stopped | null {
      clearTimeout(leave);
      if (stopped) child.signal('SIGKILL');
      return stopped;
    },
  };
}

/* A command's limit: its whole time, or, where it prepares a repository, how long it says nothing. */
function timeLimit(watched: boolean, stop: (why: Stopped) => void) {
  let timer: NodeJS.Timeout | undefined;
  const wait = () => {
    clearTimeout(timer);
    timer = setTimeout(() => stop(watched ? 'silent' : 'slow'), watched ? GIT_SILENCE_MS : GIT_TIMEOUT_MS);
  };
  wait();
  return {
    heard: () => {
      if (watched) wait();
    },
    end: () => clearTimeout(timer),
  };
}

type Ended = Awaited<GitProcess['ended']>;

/* The failure of a git process, with how it ended and how long it ran. */
function runFailure(args: string[], secret: string, { code, signal, error }: Ended, stopped: Stopped | null, said: Pick<ChildOutcome, 'stderr' | 'stderrTruncated'>, ms: number): GitPreparationError {
  const outcome: ChildOutcome = { kind: 'child', exitCode: code, signal, osCode: (error as NodeJS.ErrnoException | undefined)?.code ?? null, ...said };
  const after = ` after ${took(ms)}`, action = actionOf(args);
  const ending = stopped ? stoppedEnding(stopped, after) : endingOf(outcome, after);
  return gitPreparationFailure(outcome, ['clone', 'fetch', 'ls-remote'].includes(action), [secret], action, ending);
}

/* Runs git, and says how it ended where it failed. start: begins the process; tests pass one they drive. */
export function gitRunner(start: (args: string[], opts: GitOptions) => GitProcess = startGit): Git {
  return (args, opts) =>
    new Promise((resolve, reject) => {
      opts.signal?.throwIfAborted();
      const began = Date.now(), secret = opts.env.HH_GIT_PASSWORD ?? '';
      const child = start(args, opts);
      const printed = printout(secret), stopping = stopper(child);
      const limit = timeLimit(opts.watched === true, why => stopping.stop(why));
      const calledOff = () => stopping.stop('called off');
      opts.signal?.addEventListener('abort', calledOff, { once: true });
      child.stdout.on('data', (chunk: Buffer) => {
        limit.heard();
        if (!printed.output(chunk)) stopping.stop('too much output');
      });
      child.stderr.setEncoding('utf8').on('data', (text: string) => {
        limit.heard();
        printed.said(text);
      });
      void child.ended.then(ended => {
        limit.end();
        opts.signal?.removeEventListener('abort', calledOff);
        const stopped = stopping.end();
        if (!stopped && !ended.error && ended.code === 0) resolve(printed.whole());
        else reject(runFailure(args, secret, ended, stopped, printed.rest(), Date.now() - began));
      });
    });
}

export const realGit: Git = gitRunner();

/* What the agent's program gets for the turn, so its own git commands reach the repository too. The helper answers only
   the repository's host, so a clone from anywhere else never gets the token. */
export function gitEnv(repo: Pick<Repo, 'url' | 'token'>): Record<string, string> {
  return repo.token ? { GIT_ASKPASS: ASKPASS, HH_GIT_PASSWORD: repo.token, HH_GIT_HOST: new URL(repo.url).host, GIT_TERMINAL_PROMPT: '0' } : { GIT_TERMINAL_PROMPT: '0' };
}

type Owner = { user: JobUser | null; home: string | null };

/* The environment of the node's git in an agent's folder: nothing of the node's own but where programs are. */
export const gitRunEnv = (owner: Owner, repoEnv: Record<string, string>, workDir: string): NodeJS.ProcessEnv =>
  ({ PATH: process.env.PATH ?? '/usr/local/bin:/usr/bin:/bin', HOME: owner.home ?? process.env.HOME ?? workDir, ...repoEnv });

/* The commit a clone or worktree of the agent stands at, read as the agent's user, or null when it names none. */
export async function headOf(dir: string, owner: Owner, git: Git = realGit): Promise<string | null> {
  const head = await git(['rev-parse', '--verify', 'HEAD'], { cwd: dir, user: owner.user, env: { PATH: process.env.PATH ?? '/usr/local/bin:/usr/bin:/bin', HOME: owner.home ?? process.env.HOME ?? dir, GIT_TERMINAL_PROMPT: '0' } }).catch(() => '');
  return /^[0-9a-f]{40}$/.test(head) ? head : null;
}

/* Preserve an author the clone was given separately from Hornhoof's setting. */
async function setRepoAuthor(author: Repo['author'], run: (args: string[]) => Promise<string>): Promise<void> {
  const AUTHOR = [['user.name', 'hornhoof.username'], ['user.email', 'hornhoof.useremail']] as const;
  if (author) {
    const values = [author.name, author.email];
    for (const [i, [key]] of AUTHOR.entries()) await run(['config', '--', key, values[i]!]);
    for (const [i, [, note]] of AUTHOR.entries()) await run(['config', '--', note, values[i]!]);
  } else {
    const local = (key: string) => run(['config', '--local', '--get', key]).catch(() => '');
    if (!(await local(AUTHOR[0][1]))) return;
    for (const [key, note] of AUTHOR) {
      const noted = await local(note);
      if (noted && (await local(key)) === noted) await run(['config', '--local', '--unset', key]);
      await run(['config', '--local', '--unset', note]).catch(() => '');
    }
  }
}

/* The repository's clone inside the agent's folder: cloned once, then left to the agent, pointed at the address
   Hornhoof has now. A folder of the same name that is no clone stays untouched and the turn fails. objects: the node's
   store of the repository's objects the clone may read (git-objects.ts); none keeps the clone's objects its own alone. */
export async function prepareRepo(workDir: string, repo: Repo, owner: Owner, git: Git = realGit, signal?: AbortSignal, objects?: SharedObjects): Promise<Record<string, string>> {
  const name = repoFolder(repo.url);
  const target = join(workDir, name);
  const env = gitEnv(repo);
  const run = (args: string[], cwd: string, how: Pick<GitOptions, 'watched' | 'signal'> = {}) =>
    git(args, { cwd, user: owner.user, env: gitRunEnv(owner, env, workDir), ...how });
  const place = { url: repo.url, target, run, signal };
  if (!existsSync(target)) {
    const clone = (more: string[]) => run(['clone', '--progress', ...more, '--branch', repo.branch, '--', repo.url, target], workDir, { watched: true, signal });
    await (objects ? cloneShared(objects, place, clone) : clone([]));
  } else if (!existsSync(join(target, '.git'))) {
    throw new Error(`./${name} in the agent's folder is not a clone of ${repo.url}. Move it away so Hornhoof can clone the repository there.`);
  } else {
    if ((await run(['remote', 'get-url', 'origin'], target)) !== repo.url) await run(['remote', 'set-url', 'origin', repo.url], target);
    if (objects) await keepShared(objects, place);
  }
  /* Set each turn, so a changed author reaches clones made before. Hornhoof notes the author it set, so one taken away in
     Hornhoof leaves the clone too, while one the clone was given otherwise stays. */
  await setRepoAuthor(repo.author, args => run(args, target));
  return env;
}
