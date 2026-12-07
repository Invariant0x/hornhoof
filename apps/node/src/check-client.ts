import { randomUUID } from 'node:crypto';
import { CHECK_LEASE_MS, CheckQueueRequest, type CheckOptions, type CheckQueueReply } from '@hornhoof/protocol';

/* weight: light for a short check of named files, which a spent disk budget does not hold back; heavy, the default, for
   whole parts, builds and dependencies (#2374). */
export type SlotOptions = CheckOptions & { label?: string; agentId?: string; jobId?: string; weight?: 'light' | 'heavy' };
export type CheckLease = { id: string; signal: AbortSignal; release(): void };
/* again: a place in the queue claimed again once the node was back, which the server may have ended while it was away. */
type Pending = { options: SlotOptions; frame: CheckQueueRequest; stop: AbortController; state: 'queued' | 'running'; again?: boolean; resolve(lease: CheckLease): void; reject(reason: unknown): void; detach(): void };

/* A connection that drops for a moment takes no lease with it (#1060): the leases wait as long as the server keeps them,
   and are claimed again once the node is back. One away longer loses them, and what runs under them stops. A place that
   still waits in the queue holds nothing on the machine: it waits through any time away, as the server restarting for
   its update is, and is claimed again as a new place once back (#2295). */
export class CheckClient {
  private connected = false;
  private refusal: string | null = null;
  private heavyRefusal: string | null = null;
  refusalChanged: (() => void) | undefined;
  recheckRefusal: (() => Promise<void>) | undefined;
  isOnline(): boolean { return this.connected; }
  /* Pending claims can be granted at any time. Aborted holders still own their slot during cleanup. */
  leaseIds(): string[] { return [...this.entries.keys()]; }
  /* Why a heavy check would wait now, which says why any would. */
  refused(): string | null { return this.refusal ?? this.heavyRefusal; }
  /* reason holds every new check back, heavy those that are not light alone; queued ones they hold back go. */
  refuse(reason: string | null, heavy: string | null = null): void {
    if (reason === this.refusal && heavy === this.heavyRefusal) return;
    this.refusal = reason;
    this.heavyRefusal = heavy;
    for (const [id, entry] of this.entries) {
      const why = entry.state === 'queued' ? this.refusalOf(entry.options) : null;
      if (why) { this.release(id); entry.reject(new Error(why)); }
    }
    this.refusalChanged?.();
  }
  private refusalOf(options: SlotOptions): string | null { return this.refusal ?? (options.weight === 'light' ? null : this.heavyRefusal); }
  private readonly entries = new Map<string, Pending>();
  /* Releases that did not reach the server, retried when the socket reopens. */
  private readonly letGo = new Set<string>();
  private away: NodeJS.Timeout | undefined;
  constructor(private readonly send: (frame: CheckQueueRequest) => boolean, private readonly graceMs = CHECK_LEASE_MS) {}

  online(value: boolean): void {
    if (this.connected === value) return;
    this.connected = value;
    if (value) { this.back(); return; }
    this.away = setTimeout(() => this.gone(), this.graceMs);
    this.away.unref();
  }

  /* The node stops: every lease ends now, with nothing to come back to. */
  stop(): void {
    this.connected = false;
    clearTimeout(this.away);
    this.gone(true);
  }

  private back(): void {
    clearTimeout(this.away); this.away = undefined;
    for (const id of this.letGo) if (this.sendRelease(id)) this.letGo.delete(id);
    for (const [id, entry] of this.entries) {
      if (entry.stop.signal.aborted) continue;
      if (entry.state === 'running') { this.publish(id, entry, { ...entry.frame, resume: true } as CheckQueueRequest); continue; }
      entry.again = true;
      this.publish(id, entry, entry.frame);
    }
  }

  private gone(all = false): void {
    this.away = undefined;
    for (const [id, entry] of this.entries) if (all || entry.state === 'running') this.lost(id, entry);
  }

  /* The server ended a place claimed again while it was away: the place is claimed once more, under a new name. */
  private claimAgain(id: string, entry: Pending): void {
    this.entries.delete(id);
    const next = randomUUID();
    entry.frame = this.request(next, entry.options); entry.again = false;
    this.entries.set(next, entry);
    this.publish(next, entry, entry.frame);
  }

  async acquire(options: SlotOptions = {}): Promise<CheckLease> {
    options.signal?.throwIfAborted();
    if (this.refusalOf(options)) await this.recheckRefusal?.();
    options.signal?.throwIfAborted();
    const refusal = this.refusalOf(options);
    if (refusal) throw new Error(refusal);
    if (!this.connected) throw new Error('Machine check queue is offline.');
    const id = randomUUID(), frame = this.request(id, options);
    return new Promise((resolve, reject) => {
      /* By the name the place has now, which a place claimed again has changed. */
      const abort = () => { this.release(entry.frame.id); reject(options.signal?.reason); };
      const entry: Pending = { options, frame, stop: new AbortController(), state: 'queued', resolve, reject, detach: () => options.signal?.removeEventListener('abort', abort) };
      this.entries.set(id, entry);
      options.signal?.addEventListener('abort', abort, { once: true });
      this.publish(id, entry, frame);
    });
  }

  private request(id: string, options: SlotOptions): CheckQueueRequest {
    return CheckQueueRequest.parse({ type: 'check.acquire', id, label: options.label ?? 'Heavy check', ...(options.agentId ? { agentId: options.agentId } : {}), ...(options.jobId ? { jobId: options.jobId } : {}) });
  }

  private publish(id: string, entry: Pending, frame: CheckQueueRequest): void {
    try { if (!this.send(frame)) this.lost(id, entry); }
    catch (error) { this.lost(id, entry, error); }
  }

  receive(reply: CheckQueueReply): void {
    const entry = this.entries.get(reply.id);
    if (!entry) return;
    if (reply.state === 'ended') {
      if (entry.state === 'queued' && entry.again) this.claimAgain(reply.id, entry);
      else this.lost(reply.id, entry);
      return;
    }
    entry.again = false;
    if (entry.state === 'running') return;
    if (reply.state === 'queued') { this.position(reply.id, entry, reply.position); return; }
    entry.state = 'running'; entry.detach();
    const signals = [entry.stop.signal, ...(entry.options.signal ? [entry.options.signal] : [])];
    entry.resolve({ id: reply.id, signal: AbortSignal.any(signals), release: () => this.release(reply.id) });
  }

  waiting(agentId: string, jobId?: string | null): boolean {
    return this.connected && [...this.entries.values()].some(entry => entry.state === 'queued' && entry.options.agentId === agentId && (!jobId || !entry.options.jobId || entry.options.jobId === jobId));
  }

  private position(id: string, entry: Pending, position: number): void {
    try { entry.options.onPosition?.(position); }
    catch (error) { this.release(id); entry.reject(error); }
  }

  private release(id: string): void {
    const entry = this.entries.get(id);
    if (!entry) return;
    entry.detach(); this.entries.delete(id);
    const sent = this.connected && this.sendRelease(id);
    if (!sent) this.letGo.add(id);
  }

  private sendRelease(id: string): boolean {
    try { return this.send({ type: 'check.release', id }); }
    catch { return false; }
  }

  private lost(id: string, entry: Pending, reason: unknown = new Error('Machine check queue lease was lost.')): void {
    entry.stop.abort(reason); entry.detach();
    if (entry.state === 'queued') { this.entries.delete(id); entry.reject(reason); }
  }
}
