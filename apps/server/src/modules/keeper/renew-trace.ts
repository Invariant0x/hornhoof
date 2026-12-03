import { randomUUID } from 'node:crypto';
import { LEASE_MS, type Clocks, type Held, type LeaseStep } from './lease.js';

export type RenewalProofSource = 'link' | 'sync_copy' | 'all_holders' | 'grace';
type Outcome = 'renewed' | 'declined' | 'timeout' | 'error';
type Stage = 'queue' | 'connect' | 'update' | 'end_sessions';
type Update = {
  sql_outcome: 'ack' | 'error';
  db_outcome: 'updated' | 'no_match' | 'unknown';
  sql_elapsed_ms: number;
  rows?: number;
  sqlstate?: string;
};

/* One selected term, at most four lines per attempt, including a late driver result. */
const MAX_ATTEMPTS = 300;

export function configuredRenewTraceTerm(value: string | undefined): number | undefined {
  const term = Number(value);
  return Number.isSafeInteger(term) && term > 0 ? term : undefined;
}

function sqlstate(err: unknown): string | undefined {
  const code = (err as { code?: unknown } | null | undefined)?.code;
  return typeof code === 'string' && /^[A-Z0-9]{5}$/.test(code) ? code : undefined;
}

function fenceReason(why: string): string {
  if (why.startsWith('no renewal for ')) return 'lease_expired';
  if (why.startsWith('a tick came ')) return 'tick_late';
  if (why.startsWith('the clock went back ')) return 'clock_moved_back';
  return 'another_leader';
}

export class RenewalTrace {
  private readonly run = randomUUID();
  private attempts = 0;

  constructor(private readonly term: number, private readonly now: () => Clocks, private readonly log: (line: string) => void) {}

  begin(held: Held, tick: Clocks): RenewalAttempt | undefined {
    if (held.term.number !== this.term || this.attempts >= MAX_ATTEMPTS) return undefined;
    return new RenewalAttempt(this.run, ++this.attempts, held, tick, this.now, this.log);
  }
}

/* Shared by the holder's deadline and the driver promise, which can settle independently. */
export class RenewalAttempt {
  private proof: Clocks | null | undefined;
  private proofSource: RenewalProofSource | 'unknown' = 'unknown';
  private stage: Stage = 'queue';
  private variant: 'normal' | 'kept' = 'normal';
  private sentAt?: Clocks;
  private update?: Update;
  private finished = false;

  constructor(
    private readonly run: string, private readonly attempt: number, private readonly held: Held, private readonly tick: Clocks,
    private readonly now: () => Clocks, private readonly log: (line: string) => void,
  ) {}

  source = (source: RenewalProofSource): void => { this.proofSource = source; };

  observeProof(proof: Clocks | null): void {
    this.proof = proof;
  }

  skippedStep(step: LeaseStep, stopped: boolean): void {
    if (step.do === 'fence') return this.decision('fence', fenceReason(step.why));
    if (step.do === 'renew' && stopped) return this.skip('sync_blocked');
    if (step.do === 'none') this.skipProof();
  }

  private skipProof(): void {
    if (this.proof === null) return this.skip('proof_missing');
    const sent = this.proof ?? this.tick;
    this.skip(sent.mono <= this.held.sent.mono ? 'proof_not_newer' : 'proof_stale');
  }

  skip(reason: 'proof_missing' | 'proof_not_newer' | 'proof_stale' | 'sync_blocked' | 'lease_expired'): void {
    this.decision('skip', reason);
  }

  renew(budget: number, kept: boolean): void {
    this.variant = kept ? 'kept' : 'normal';
    this.decision('renew', undefined, budget);
  }

  private decision(decision: 'skip' | 'renew' | 'fence', reason?: string, budget?: number): void {
    const proof = this.proof;
    const source = proof ? this.proofSource : proof === null ? 'none' : 'not_required';
    this.emit('lease.renew_decision', this.tick, {
      decision, reason, until_ms: this.held.sent.wall + LEASE_MS, budget_ms: budget,
      proof: proof ? {
        source, age_wall_ms: this.tick.wall - proof.wall, age_mono_ms: this.tick.mono - proof.mono,
        newer: proof.mono > this.held.sent.mono,
      } : { source },
    });
  }

  connecting(): void {
    this.stage = 'connect';
  }

  sent(pid: number | undefined, budget: number): void {
    this.stage = 'update';
    this.sentAt = this.now();
    this.emit('lease.renew_sql_sent', this.sentAt, {
      variant: this.variant, budget_ms: budget,
      backend_pid: typeof pid === 'number' && Number.isSafeInteger(pid) && pid > 0 ? pid : undefined,
    });
  }

  acknowledged(rows: number): void {
    this.updateResult(rows ? 'updated' : 'no_match', rows);
  }

  driverFailed(err: unknown): void {
    this.updateResult('unknown', undefined, sqlstate(err));
  }

  private updateResult(dbOutcome: Update['db_outcome'], rows?: number, state?: string): void {
    if (!this.sentAt) return;
    const at = this.now();
    this.update = { sql_outcome: rows === undefined ? 'error' : 'ack', db_outcome: dbOutcome, rows, sqlstate: state, sql_elapsed_ms: at.mono - this.sentAt.mono };
    if (this.finished) this.emit('lease.renew_result', at, { scope: 'sql', stage: 'update', ...this.update });
  }

  endingSessions(): void {
    this.stage = 'end_sessions';
  }

  finish(outcome: Outcome, err?: unknown): void {
    const at = this.now();
    this.finished = true;
    const update = this.update ?? this.unansweredUpdate(at);
    this.emit('lease.renew_result', at, {
      scope: 'attempt', stage: this.stage, outcome, ...update, sqlstate: sqlstate(err) ?? this.update?.sqlstate,
    });
  }

  private unansweredUpdate(at: Clocks): object {
    return {
      db_outcome: 'unknown',
      sql_outcome: this.sentAt ? 'unanswered' : undefined,
      sql_elapsed_ms: this.sentAt && at.mono - this.sentAt.mono,
    };
  }

  private emit(event: string, at: Clocks, fields: object): void {
    const { number, machine, split } = this.held.term;
    try {
      this.log(`lease.trace ${JSON.stringify({
        event, keeper_run_id: this.run, term: { number, machine, split }, attempt_id: this.attempt,
        utc: new Date(at.wall).toISOString(), mono_ms: at.mono, ...fields,
      })}`);
    } catch {
      /* A diagnostic sink cannot get in the way of the lease. */
    }
  }
}
