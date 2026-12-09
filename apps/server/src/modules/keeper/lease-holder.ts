import type { LeaseKind, LeaseSync, Term } from '../../db/net.js';
import type { CommitSetting, LeaseStore } from './lease-store.js';
import { lateTickMs, LEASE_MS, leaseValid, nextLeaseStep, renewalTimeoutMs, timedOut, waitedUntil, type Clocks, type Held, type LeaseStep } from './lease.js';
import { RenewalTrace, type RenewalAttempt, type RenewalProofSource } from './renew-trace.js';
import type { Mode } from './state.js';
import { reasonOf as messageOf } from './machine-keys.js';

export type LeaseHolderOptions = {
  /* Null: this keeper has no database to hold a lease in, and never leads. */
  lease: LeaseStore | null;
  /* Whether an update has the company in maintenance; null when it cannot be told now. */
  updaterBusy: () => boolean | null;
  now?: () => Clocks;
  pruneEveryMs?: number;
  log: (line: string) => void;
  renewTraceTerm?: number;
  /* What the sync controller says: the flag a lease is taken and renewed under, none while nothing may be confirmed,
     and whether to renew at all. Without it the machine keeps the data alone, as one that has no copies does. */
  sync?: { flag(): LeaseSync | null; renew(): boolean };
  /* Called when a lease this machine held has ended. */
  onEnd?: () => void;
  /* Whether the keeper hands the server over to another machine now: it ended its lease itself, and while this holds
     none is taken or renewed. */
  hold?: () => boolean;
  /* What a lease goes by once another machine holds a copy that finished. needed: whether one does, null while that
     cannot be told yet, and then nothing is taken. proof: when the newest proof was sent. ended: why the lease must
     end now. entry: what lets this keeper take a lease when it holds none, with the term to take. clear: called at
     each take. Without it, and while none is needed, a lease is taken and renewed as on a machine that keeps the data
     alone. */
  proofs?: { needed(): boolean | null; proof(source?: (value: RenewalProofSource) => void): Clocks | null; ended(): string | null; entry(): { sent: Clocks; term: Term } | null; clear(): void };
  /* The fsync p99 this machine measured of its disk, none before it has one: a tick may come later on a slow disk. */
  fsyncP99?: () => number | null;
  /* Whether no other machine could lead now. A late tick then ends nothing, since no stall here can make two leaders.
     Without it another could, and a late tick ends the lease. */
  sole?: () => boolean;
  /* Why no other machine can lead now while this one holds that term, in words, or null where one may; renewed: what the
     last renewal that committed was sent by. Where none can, a lease whose database does not answer in time is kept past
     its time. Without it another may. */
  noRival?: (term: Term, renewed: Clocks) => string | null;
};

/* What Postgres says when its disk is full. */
const DISK_FULL = '53100';
const isDiskFull = (err: unknown): boolean => {
  const coded = err as { code?: unknown; cause?: { code?: unknown } } | null;
  return coded?.code === DISK_FULL || coded?.cause?.code === DISK_FULL;
};

const PRUNE_EVERY_MS = 60_000;
/* A setting that did not hold after the keeper set it is set again no sooner than this. */
const COMMIT_RETRY_MS = 60_000;
const ENDED = 'the sessions of the app and the agents were ended, and Hornhoof only reads here until it takes a new term';
const clocksNow = (): Clocks => ({ wall: Date.now(), mono: performance.now() });

/* Holds this machine's lease in the database, a tick at a time, and says from it what the app may do: lead only under a
   normal lease that still stands by both clocks and with every fence seen to hold. A call to the database that fails
   changes nothing here, so a lease nobody could renew lapses by itself. */
export class LeaseHolder {
  private held: Held | null = null;
  /* The last term this keeper held a lease under in this run; none before its first. */
  private termHeld: Term | null = null;
  private last: Clocks | null = null;
  private maintenance = false;
  /* What the last look at the fences found. Null until the first look: nothing is known to hold yet. */
  private problems: string[] | null = null;
  private prunedAt: number | null = null;
  private pruning = false;
  /* What the last look found of the setting a session gets without asking: a line while it is not on, none while it is. */
  private commitProblems: string[] = [];
  /* When the keeper last set it on, by the monotonic clock. */
  private commitSetAt: number | null = null;
  private othersHold = false;
  /* The last write of the lease failed for a full disk. */
  private diskFull = false;
  /* What the last renewal failed with when the database did not answer it in time; null once one is answered. */
  private unanswered: string | null = null;
  /* Whether the log says already that the lease is kept past its time. */
  private keptSaid = false;
  /* The last line of each kind, so that a trouble that goes on is said once. */
  private readonly said = new Map<string, string>();
  private readonly now: () => Clocks;
  private readonly renewTrace?: RenewalTrace;

  constructor(private readonly opts: LeaseHolderOptions) {
    this.now = opts.now ?? clocksNow;
    if (opts.renewTraceTerm !== undefined) this.renewTrace = new RenewalTrace(opts.renewTraceTerm, this.now, opts.log);
  }

  mode(): Mode {
    if (this.maintenance) return 'maintenance';
    return this.stands()?.kind === 'normal' && this.problems?.length === 0 && this.commitProblems.length === 0 && this.flag() !== null ? 'lead' : 'read';
  }

  /* The flag a lease stands under now. Alone is untrue while another machine is listed as holding the data, and then
     counts as none: the two could else both lead. */
  private flag(): LeaseSync | null {
    const flag = this.opts.sync ? this.opts.sync.flag() : 'alone';
    return flag === 'alone' && this.othersHold ? null : flag;
  }

  /* The term this machine leads or migrates under, while its lease stands. */
  term(): Term | null {
    return this.stands()?.term ?? null;
  }

  /* The lease that stands now: its term, its kind, and when it ends by the wall clock, which is past for a lease kept
     past its time; none while none stands. */
  standing(): { term: Term; kind: LeaseKind; until: number } | null {
    const held = this.stands();
    return held && { term: held.term, kind: held.kind, until: held.sent.wall + LEASE_MS };
  }

  /* The lease held while it stands: within its time, or kept past it. In the database it ends by its time either way, so
     nothing commits under a kept lease until a renewal does. */
  private stands(): Held | null {
    return this.held && (leaseValid(this.held, this.now()) || this.whyKept() !== null) ? this.held : null;
  }

  /* Why the lease held may stand past its time, null where it may not: the database did not answer its renewal in time,
     the sync controller would still have it renewed under a flag, and no other machine can lead now. */
  private whyKept(): string | null {
    if (!this.held || this.unanswered === null || this.flag() === null || this.opts.sync?.renew() === false) return null;
    const alone = this.opts.noRival?.(this.held.term, this.held.sent) ?? null;
    return alone === null ? null : `the database did not answer its renewal in time (${this.unanswered}), and ${alone}`;
  }

  /* Whether it still holds a lease it has not let go of, standing or run out: one that ran out is fenced at the next tick. */
  holding(): boolean {
    return this.held !== null;
  }

  /* Whether the last write of the lease failed for a full disk. */
  full(): boolean {
    return this.diskFull;
  }

  /* The term of the last lease this keeper held, standing or not. */
  lastTerm(): Term | null {
    return this.held?.term ?? this.termHeld;
  }

  async tick(): Promise<void> {
    const busy = this.opts.updaterBusy();
    if (busy !== null) this.maintenance = busy;
    const { lease } = this.opts;
    if (!lease) return;
    /* The keeper that hands the server over fenced the lease itself: this one lets go of it, and asks nothing until
       the switch is over. A switch that was called off leaves it to take its next term. */
    if (this.opts.hold?.()) {
      this.held = null;
      this.last = null;
      return;
    }
    const now = this.now();
    const needed = this.opts.proofs ? this.opts.proofs.needed() : false;
    /* Whether a proof is needed is not known yet: nothing is taken on a guess. */
    if (needed === null && this.held === null) {
      this.last = now;
      return;
    }
    const trace = this.traceFor(now);
    const step = this.nextStep(now, needed === false ? null : this.opts.proofs!, trace);
    this.last = now;
    await this.take(lease, step, now, trace);
    this.startPrune(lease, now);
  }

  private traceFor(now: Clocks): RenewalAttempt | undefined {
    return this.held ? this.renewTrace?.begin(this.held, now) : undefined;
  }

  /* What this tick does with the lease. proofs: what it goes by, none while no proof is needed. A lease that starts to
     be kept past its time is said once, until a renewal or a new take. */
  private nextStep(now: Clocks, proofs: LeaseHolderOptions['proofs'] | null, trace?: RenewalAttempt): LeaseStep {
    const why = this.held && !leaseValid(this.held, now) ? this.whyKept() : null;
    const step = nextLeaseStep({
      now, last: this.last, held: this.held, maintenance: this.maintenance, kept: why !== null,
      lateMs: this.lateMs(),
      ...(proofs ? this.proofInputs(proofs, trace) : {}),
    });
    if (why !== null && step.do !== 'fence') this.sayKept(why);
    return step;
  }

  private proofInputs(proofs: NonNullable<LeaseHolderOptions['proofs']>, trace?: RenewalAttempt) {
    const proof = proofs.proof(trace?.source);
    const ended = this.held ? proofs.ended() : null;
    trace?.observeProof(proof, ended !== null);
    return { proof, ended, entry: this.held ? undefined : proofs.entry() };
  }

  private sayKept(why: string): void {
    if (this.keptSaid) return;
    this.keptSaid = true;
    this.opts.log(`The lease is kept past its time, since ${why}. Nothing is written until a renewal commits.`);
  }

  /* How late a tick may come now: without limit where no other machine could lead, else by the disk as measured. */
  private lateMs(): number {
    if (this.opts.sole?.()) return Number.POSITIVE_INFINITY;
    return lateTickMs(this.opts.fsyncP99?.() ?? null);
  }

  /* Asks whether another machine holds the company's data. An answer that cannot be had keeps the last one. */
  async guard(): Promise<void> {
    const others = await this.opts.lease?.othersHoldData().catch(() => null);
    if (others === null || others === undefined) return;
    this.othersHold = others;
    this.sayOnce('alone', others ? "Another machine holds the company's data, so this machine does not lead alone." : '');
  }

  /* Looks at every fence, and at the setting a session commits under, which a fence needs to be on. A look that fails keeps
     what the last one found. */
  async look(): Promise<void> {
    const { lease } = this.opts;
    const found = await lease?.problems().catch(() => undefined);
    if (lease === null || lease === undefined || found === undefined) return;
    await this.lookAtCommit(lease);
    const all = [...found, ...this.commitProblems];
    this.problems = found;
    this.sayOnce('fences', all.length ? `Hornhoof does not lead here until this is fixed: ${all.join('; ')}.` : '');
  }

  /* net.assert_lease lets a commit through only under on. The app and the agents ask for it themselves, and a session left
     to the server gets what its file says, so a file that says anything else is put right, with the finding said, as often
     as once a minute; what the keeper cannot change, as a setting the server was started with, is a fence that does not
     hold. A look that fails keeps what the last one found. */
  private async lookAtCommit(lease: LeaseStore): Promise<void> {
    const seen = await lease.commitSetting().catch(() => undefined);
    if (seen === undefined) return;
    if (seen.setting !== 'on' && (await this.putCommitRight(lease, seen))) {
      this.commitProblems = [];
      return;
    }
    this.commitProblems = seen.setting === 'on' ? [] : [`synchronous_commit is "${seen.setting}" for a session that sets none (the ${seen.source}), and the fence lets a commit through only under "on"`];
    if (seen.setting === 'on') this.sayOnce('commit', '');
  }

  /* Whether the setting stands on after the keeper set it, which it does only when a file gave the other and only once a minute. */
  private async putCommitRight(lease: LeaseStore, seen: CommitSetting): Promise<boolean> {
    const now = this.now().mono;
    if (seen.source !== 'configuration file' || (this.commitSetAt !== null && now - this.commitSetAt < COMMIT_RETRY_MS)) return false;
    this.commitSetAt = now;
    if (!(await lease.commitOn().then(() => true, () => false))) return false;
    this.sayOnce('commit', `A session that sets no commit setting got "${seen.setting}" here, from the ${seen.source}, and the fence lets a commit through only under "on": the keeper set it on and reloaded.`);
    return (await lease.commitSetting().catch(() => undefined))?.setting === 'on';
  }

  /* A lease is taken and renewed only under a flag, and renewed only while the sync controller lets it: without either
     it takes none, and the one it holds lapses, so the app reads. */
  private async take(lease: LeaseStore, step: LeaseStep, since: Clocks, trace?: RenewalAttempt): Promise<void> {
    const flag = this.flag();
    const stopped = flag === null || this.opts.sync?.renew() === false;
    trace?.skippedStep(step, stopped);
    if (step.do === 'take') return stopped ? undefined : this.takeTerm(lease, step, flag, since);
    if (step.do === 'renew') return stopped ? undefined : this.renew(lease, step, flag, since, trace);
    if (step.do === 'fence') return this.fence(lease, step.why);
  }

  /* since: when the tick that asks it began, which its lateness counts from. */
  private async takeTerm(lease: LeaseStore, step: Extract<LeaseStep, { do: 'take' }>, flag: LeaseSync, since: Clocks): Promise<void> {
    const asked = this.now();
    try {
      const term = step.term ? await lease.take(step.kind, new Date(step.sent.wall + LEASE_MS), flag, step.term) : await lease.take(step.kind, new Date(step.sent.wall + LEASE_MS), flag);
      this.last = waitedUntil(since, asked, this.now(), renewalTimeoutMs(this.opts.fsyncP99?.() ?? null));
      this.held = { term, kind: step.kind, sent: step.sent };
      this.termHeld = term;
      this.diskFull = false;
      this.unanswered = null;
      this.keptSaid = false;
      /* What was proved before this take proves nothing of the new lease. */
      this.opts.proofs?.clear();
      this.sayOnce('take', '');
      this.opts.log(`This machine leads under term ${term.number}.`);
    } catch (err) {
      this.diskFull = isDiskFull(err);
      this.sayOnce('take', `Could not take a lease: ${messageOf(err)}.`);
    }
  }

  /* A renewal is waited for as long as the lease it renews still stands, on either clock, however long the disk keeps its
     commit: one given up and sent again would wait behind the first one's commit for the row and then for its own, and
     its first answer would be lost. The tick waits for it, so no other UPDATE goes while it waits. One that gets no answer
     in that time changes nothing: its outcome is unknown, and only a renewal whose answer came counts, from when it was
     sent. The next tick fences the lease that ended, or asks again while one is kept past its time: the wait itself makes
     that tick no late one. */
  private async renew(lease: LeaseStore, step: Extract<LeaseStep, { do: 'renew' }>, flag: LeaseSync, since: Clocks, trace?: RenewalAttempt): Promise<void> {
    const held = this.held!;
    const asked = this.now();
    /* A renewal that lands after the lease ended keeps nothing, and would only put off the fence of the next tick. None at
       all once it ended. A lease kept past its time has the disk's own time, and its renewal says it is a kept one. */
    const left = Math.min(held.sent.wall + LEASE_MS - asked.wall, held.sent.mono + LEASE_MS - asked.mono);
    const past = !(left > 0);
    if (past && this.whyKept() === null) return trace?.skip('lease_expired');
    const within = past ? renewalTimeoutMs(this.opts.fsyncP99?.() ?? null) : left;
    trace?.renew(within, past);
    const renewed = await this.answered(() => lease.renew(held.term, step.kind, new Date(step.sent.wall + LEASE_MS), step.endSessions, flag, within, past, trace), trace);
    this.last = waitedUntil(since, asked, this.now(), within);
    if (!renewed) return;
    this.held = { term: held.term, kind: step.kind, sent: step.sent };
    this.diskFull = false;
    this.keptSaid = false;
    this.sayOnce('renew', '');
  }

  /* Whether the renewal committed. Whether the database answered it at all is noted: only a lease whose renewal ran out
     of time may be kept past its own. */
  private async answered(renewal: () => Promise<boolean>, trace?: RenewalAttempt): Promise<boolean> {
    try {
      const renewed = await renewal();
      this.unanswered = null;
      trace?.finish(renewed ? 'renewed' : 'declined');
      return renewed;
    } catch (err) {
      const timeout = timedOut(err);
      this.unanswered = timeout ? messageOf(err) : null;
      this.diskFull = isDiskFull(err);
      trace?.finish(timeout ? 'timeout' : 'error', err);
      this.sayOnce('renew', `Could not renew the lease: ${messageOf(err)}.`);
      return false;
    }
  }

  private async fence(lease: LeaseStore, why: string): Promise<void> {
    this.held = null;
    this.opts.log(`The lease ended (${why}): ${ENDED}.`);
    this.opts.onEnd?.();
    /* A fence that cannot be written ends nothing early. A renewal on its way may still land after it, a kept one on a
       lease that lapsed too, and then stands no longer than its proof gives an ordinary renewal. */
    await lease.fence().catch((err: unknown) => {
      if (isDiskFull(err)) this.diskFull = true;
    });
  }

  /* Runs journal pruning asynchronously on the background connection so slow pruning never blocks lease ticks. */
  private startPrune(lease: LeaseStore, now: Clocks): void {
    this.prunedAt ??= now.mono;
    if (this.maintenance || this.pruning || now.mono - this.prunedAt < (this.opts.pruneEveryMs ?? PRUNE_EVERY_MS)) return;
    this.prunedAt = now.mono;
    this.pruning = true;
    void lease.prune().then(
      () => this.sayOnce('prune', ''),
      (err: unknown) => this.sayOnce('prune', `Could not prune the journal: ${messageOf(err)}.`),
    ).finally(() => {
      this.pruning = false;
    });
  }

  /* Says a line when it differs from the last of its kind; an empty line only forgets that one. */
  private sayOnce(kind: string, line: string): void {
    if (this.said.get(kind) === line) return;
    this.said.set(kind, line);
    if (line) this.opts.log(line);
  }
}
