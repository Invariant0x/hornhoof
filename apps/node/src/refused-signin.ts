import { createHash } from 'node:crypto';
import { chmodSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { CredKind, ProviderId } from '@hornhoof/protocol';
import { applyCredential, heldCredential, isSpare, keepRefusedSignIn, ownSignIn, refusedSignIn } from './credentials.js';
import type { JobUser } from './isolation.js';
import type { ProviderAdapter, RunInput } from './runner.js';
import type { TermProgram } from './terminal/programs.js';

/* The sign-in Hornhoof hands each kind of plan. */
const CRED_KINDS: Partial<Record<ProviderId, CredKind>> = {
  claude: 'claude_token',
  codex: 'codex_auth',
  kimi: 'kimi_key',
  glm: 'glm_key',
};

const INITIAL_RECHECK_TICKS = 6;
const MAX_RECHECK_TICKS = 360;
const PROBE_TIMEOUT_MS = 20_000;

const digestOf = (bytes: Uint8Array): string => createHash('sha256').update(bytes).digest('hex');
const encode = (text: string): Uint8Array => new TextEncoder().encode(text);

export type SignInWatchOptions = {
  dir: string;
  credHome: string;
  credUser: JobUser | null;
  holdsSignIn: boolean;
  provider: ProviderId | null;
  single: ProviderAdapter | null;
  livePrograms?: (() => Promise<string[]>) | null;
  /* Where a mark that could not be kept for a restart is said. */
  log?: (line: string) => void;
};

async function runOneCallProbe(oneCall: NonNullable<ProviderAdapter['oneCall']>, signal: AbortSignal): Promise<boolean> {
  const workDir = mkdtempSync(join(tmpdir(), 'hh-signin-check-'));
  try {
    chmodSync(workDir, 0o755);
    const input: RunInput = {
      prompt: 'Reply OK.',
      workDir,
      sessionId: null,
      model: null,
      secret: null,
      instructions: null,
      tools: null,
      timeoutMs: PROBE_TIMEOUT_MS,
      signal,
    };
    const res = await oneCall(input);
    return res.ok;
  } catch {
    return false;
  } finally {
    rmSync(workDir, { recursive: true, force: true });
  }
}

/* Keeps track of a sign-in its program's provider refused, rechecks transient refusals with backoff or on request so a
   short provider outage never locks a valid plan out forever, and puts back a missing Claude token file while a live
   session on this node still runs with it. The mark of a refused sign-in is kept with the node's state, so a node that
   starts again, as after an update, stays signed out on it until it changes, a turn succeeds or a recheck passes (#2424). */
export class SignInWatch {
  private readonly credKind: CredKind | null;
  /* A mark always names a sign-in, so one left from another plan differs from this one's and goes at the first look. */
  private refused: string | null;
  private backoff = INITIAL_RECHECK_TICKS;
  private ticksLeft = 0;
  private probing = false;
  private stopped = false;
  private probeStop: AbortController | null = null;
  private readonly liveTokens = new Map<string, string>();

  constructor(private readonly opts: SignInWatchOptions) {
    this.credKind = this.pickCredKind();
    this.refused = refusedSignIn(opts.dir);
    /* A mark kept from before a restart waits its first recheck as a new one does: the node asks the provider nothing as
       it starts. */
    this.ticksLeft = this.refused === null ? 0 : INITIAL_RECHECK_TICKS;
  }

  private pickCredKind(): CredKind | null {
    if (!this.opts.holdsSignIn || !this.opts.provider) return null;
    return CRED_KINDS[this.opts.provider] ?? null;
  }

  /* The plan's sign-in as its digest: the one Hornhoof gave, or else the one the program made on the machine, as in a
     terminal; empty with none, and with one that cannot be read, so a turn, the node's start and its looks go on (#2473). */
  signInNow(): string {
    try {
      const held = this.credKind ? (heldCredential(this.opts.credHome, this.credKind) ?? ownSignIn(this.opts.credHome, this.credKind)) : null;
      return held ? digestOf(held) : '';
    } catch {
      return '';
    }
  }

  /* Wraps a terminal launch so the node remembers which token a live agent session started with. */
  programFor(agentKey: string, program: TermProgram): TermProgram {
    if (this.credKind !== 'claude_token') return program;
    return {
      ...program,
      launch: input => {
        const spec = program.launch(input);
        const token = spec.env.CLAUDE_CODE_OAUTH_TOKEN?.trim();
        if (token) this.liveTokens.set(agentKey, token);
        return spec;
      },
    };
  }

  private canRestoreLive(): boolean {
    if (this.stopped || this.credKind !== 'claude_token' || isSpare(this.opts.dir)) return false;
    return Boolean(this.opts.livePrograms && this.liveTokens.size && heldCredential(this.opts.credHome, 'claude_token') === null);
  }

  private pickLiveToken(alive: Set<string>): string | null {
    for (const [agentKey, token] of [...this.liveTokens]) {
      if (!alive.has(agentKey)) this.liveTokens.delete(agentKey);
      else if (this.refused === null || digestOf(encode(token)) !== this.refused) return token;
    }
    return null;
  }

  /* Restores a deleted Claude token file on disk when a live session on this node still runs with an unrefused token. */
  async restoreFromLive(): Promise<boolean> {
    if (!this.canRestoreLive()) return false;
    const alive = new Set(await this.opts.livePrograms!().catch(() => []));
    const token = this.pickLiveToken(alive);
    if (!token) return false;
    try {
      return applyCredential(this.opts.dir, this.opts.credHome, 'claude_token', encode(token), this.opts.credUser);
    } catch {
      return false;
    }
  }

  async signedInHere(): Promise<boolean> {
    const { single, dir } = this.opts;
    if (!single) return true;
    /* Only a Codex plan's machines are told they are spare. */
    if (isSpare(dir)) return false;
    await this.restoreFromLive();
    if (this.refused !== null) {
      if (this.signInNow() === this.refused) return false;
      this.clearRefused();
    }
    return single.loggedIn();
  }

  /* The provider refused the sign-in a turn started on, the one there is now unless named. */
  noteRefused(startedOn: string = this.signInNow()): void {
    if (!this.credKind) return;
    this.refused = startedOn;
    this.keep(startedOn);
    this.backoff = INITIAL_RECHECK_TICKS;
    this.ticksLeft = this.backoff;
  }

  /* The provider refused the sign-in a turn started on: the node stays signed out on it, across a restart too (#2424). A
     sign-in that came while the turn ran is looked at afresh instead. Says whether the node is signed in now. */
  async refusedOn(startedOn: string): Promise<boolean> {
    if (this.signInNow() !== startedOn) return this.signedInHere();
    this.noteRefused(startedOn);
    return false;
  }

  /* The mark is kept for a restart where it can be: a disk that takes no write leaves it in memory. With no sign-in to
     name, none is kept, and the node finds out again on its first turn. */
  private keep(digest: string | null): void {
    try {
      keepRefusedSignIn(this.opts.dir, digest);
    } catch (err) {
      this.opts.log?.(`The refused plan sign-in could not be kept for a restart: ${err instanceof Error ? err.message : String(err)}`);
    }
  }

  /* A turn that finished cleanly on this node proved its sign-in works right now. */
  async noteTurnSucceeded(): Promise<boolean> {
    if (this.stopped || isSpare(this.opts.dir)) return false;
    const wasRefused = this.refused !== null;
    this.clearRefused();
    const restored = await this.restoreFromLive();
    return restored || wasRefused;
  }

  private canCheck(): boolean {
    return !this.stopped && this.opts.single !== null && !isSpare(this.opts.dir);
  }

  private isCurrentRefused(): boolean {
    return this.refused !== null && this.signInNow() === this.refused;
  }

  private async recheckRefusedNow(): Promise<boolean> {
    if (!this.opts.single?.oneCall || (await this.probeCurrent())) {
      this.clearRefused();
      return true;
    }
    return false;
  }

  /* An explicit retry from Hornhoof checks the provider right away instead of trusting an old refusal. */
  async checkNow(): Promise<boolean> {
    if (!this.canCheck()) return false;
    await this.restoreFromLive();
    if (this.isCurrentRefused() && !(await this.recheckRefusedNow())) return false;
    return this.signedInHere();
  }

  private dueForProbe(): boolean {
    if (!this.isCurrentRefused() || !this.opts.single?.oneCall || this.probing) return false;
    this.ticksLeft -= 1;
    return this.ticksLeft <= 0;
  }

  /* Periodic background look: puts back a missing token from a live session, and probes a refused sign-in with backoff. */
  async beforeRecheck(): Promise<void> {
    if (!this.canCheck()) return;
    await this.restoreFromLive();
    if (!this.dueForProbe()) return;
    if (await this.probeCurrent()) {
      this.clearRefused();
      return;
    }
    this.backoff = Math.min(this.backoff * 2, MAX_RECHECK_TICKS);
    this.ticksLeft = this.backoff;
  }

  stop(): void {
    this.stopped = true;
    this.probeStop?.abort();
  }

  private clearRefused(): void {
    if (this.refused !== null) this.keep(null);
    this.refused = null;
    this.backoff = INITIAL_RECHECK_TICKS;
    this.ticksLeft = 0;
  }

  private async probeCurrent(): Promise<boolean> {
    const oneCall = this.opts.single?.oneCall;
    const target = this.refused;
    if (!oneCall || target === null || this.probing) return false;
    this.probing = true;
    const controller = new AbortController();
    this.probeStop = controller;
    try {
      const ok = await runOneCallProbe(oneCall, controller.signal);
      return ok && this.refused === target;
    } finally {
      if (this.probeStop === controller) this.probeStop = null;
      this.probing = false;
    }
  }
}
