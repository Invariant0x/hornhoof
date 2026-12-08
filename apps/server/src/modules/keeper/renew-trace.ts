import { randomUUID } from 'node:crypto';
import { LEASE_MS, timedOut, type Clocks, type Held, type LeaseStep } from './lease.js';
import { KeeperQueryDeadline } from './lease-store.js';

export type RenewalProofSource = 'link' | 'name' | 'sync_copy' | 'all_holders' | 'grace';
type Outcome = 'renewed' | 'declined' | 'timeout' | 'error';
type Stage = 'queue' | 'connect' | 'update' | 'end_sessions';
type TimeoutSource = 'keeper_deadline' | 'postgres_cancel' | 'driver';
type Update = {
  sql_outcome: 'ack' | 'error';
  db_outcome: 'updated' | 'no_match' | 'unknown';
  sql_elapsed_ms: number;
  sql_mono_ms: number;
  sql_utc: Date;
  rows?: number;
  sqlstate?: string;
  sql_timeout_source?: TimeoutSource;
};
type RecordTrace = (at: Clocks, fields: object) => void;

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

function timeoutSource(err: unknown): TimeoutSource {
  if (err instanceof KeeperQueryDeadline) return 'keeper_deadline';
  return sqlstate(err) === '57014' ? 'postgres_cancel' : 'driver';
}

const LOCAL_FENCE_REASONS = [
  ['no renewal for ', 'lease_expired'],
  ['a tick came ', 'tick_late'],
  ['the clock went back ', 'clock_moved_back'],
] as const;

export class RenewalTrace {
  private readonly run = randomUUID();
  private attempts = 0;
  private readonly pending: { at: Clocks; fields: object }[] = [];

  constructor(private readonly term: number, private readonly now: () => Clocks, private readonly log: (line: string) => void) {}

  begin(held: Held, tick: Clocks): RenewalAttempt | undefined {
    if (held.term.number !== this.term || this.attempts >= MAX_ATTEMPTS) return undefined;
    return new RenewalAttempt(this.run, ++this.attempts, held, tick, this.now, this.record);
  }

  private record: RecordTrace = (at, fields) => {
    // Only admitted attempts enqueue, each producing at most four records.
    this.pending.push({ at, fields });
    if (this.pending.length === 1) setImmediate(() => this.flush()).unref();
  };

  private flush(): void {
    for (const { at, fields } of this.pending.splice(0)) {
      try {
        this.log(`lease.trace ${JSON.stringify({ utc: new Date(at.wall).toISOString(), mono_ms: at.mono, ...fields })}`);
      } catch {
        /* A diagnostic sink cannot get in the way of the lease. */
      }
    }
  }
}

/* Shared by the holder's deadline and the driver promise, which can settle independently. */
export class RenewalAttempt {
  private proof: Clocks | null | undefined;
  private proofSource: RenewalProofSource | 'unknown' = 'unknown';
  private rival = false;
  private stage: Stage = 'queue';
  private variant: 'normal' | 'kept' = 'normal';
  private sentAt?: Clocks;
  private update?: Update;
  private finished = false;

  constructor(
    private readonly run: string, private readonly attempt: number, private readonly held: Held, private readonly tick: Clocks,
    private readonly now: () => Clocks, private readonly record: RecordTrace,
  ) {}

  source = (source: RenewalProofSource): void => { this.proofSource = source; };

  observeProof(proof: Clocks | null, rival: boolean): void {
    this.proof = proof;
    this.rival = rival;
  }

  skippedStep(step: LeaseStep, stopped: boolean): void {
    if (step.do === 'fence') return this.decision('fence', this.fenceReason(step.why));
    if (step.do === 'renew' && stopped) return this.skip('sync_blocked');
    if (step.do === 'none') this.skipProof();
  }

  private fenceReason(why: string): string {
    if (this.rival) return 'another_leader';
    return LOCAL_FENCE_REASONS.find(([prefix]) => why.startsWith(prefix))?.[1] ?? 'unknown';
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

  dispatch<T>(send: () => T, pid: number | undefined, budget: number): T {
    this.stage = 'update';
    this.sentAt = this.now();
    try {
      return send();
    } finally {
      this.emit('lease.renew_sql_sent', this.sentAt, {
        variant: this.variant, budget_ms: budget,
        backend_pid: typeof pid === 'number' && Number.isSafeInteger(pid) && pid > 0 ? pid : undefined,
      });
    }
  }

  acknowledged(rows: number): void {
    this.updateResult(rows ? 'updated' : 'no_match', rows);
  }

  driverFailed(err: unknown): void {
    // Once the driver rejects this promise it cannot report a later acknowledgement here.
    this.updateResult('unknown', undefined, err);
  }

  private updateResult(dbOutcome: Update['db_outcome'], rows?: number, err?: unknown): void {
    if (!this.sentAt) return;
    const at = this.now();
    this.update = {
      sql_outcome: rows === undefined ? 'error' : 'ack', db_outcome: dbOutcome, rows, sqlstate: sqlstate(err),
      sql_timeout_source: timedOut(err) ? timeoutSource(err) : undefined,
      sql_mono_ms: at.mono, sql_utc: new Date(at.wall), sql_elapsed_ms: at.mono - this.sentAt.mono,
    };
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
      scope: 'attempt', stage: this.stage, outcome, ...update,
      error_sqlstate: sqlstate(err), timeout_source: outcome === 'timeout' ? timeoutSource(err) : undefined,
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
    this.record(at, {
      event, keeper_run_id: this.run, term: { number, machine, split }, attempt_id: this.attempt, ...fields,
    });
  }
}
