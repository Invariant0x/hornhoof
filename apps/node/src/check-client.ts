import { randomUUID } from 'node:crypto';
import { CHECK_LEASE_MS, CheckQueueRequest, type CheckOptions, type CheckQueueReply, type CheckSwept } from '@hornhoof/protocol';
import { sweepHolders } from './check-holders.js';

/* Why a slot was freed while what ran under it may still be cleaning up: its processes are gone, or rest (#2450). The words
   are for the command that held it. */
export class SlotFreed extends Error {}

/* light: a check of types, style or named test files, which needs a few GB of free disk at most where heavy work waits for
   more (#2083); weight: light for a short check of named files, which keeps no room in the machine's disk budget and which
   a spent budget does not hold back, heavy, the default, for whole parts, builds and dependencies (#2374). A check that does
   not say light counts as light where its weight is light. */
export type SlotOptions = CheckOptions & { label?: string; agentId?: string; jobId?: string; light?: boolean; weight?: 'light' | 'heavy' };
/* What holds checks back: every check; heavy work alone, which a light check goes on through (#2083); or the work that keeps
   room in the machine's disk budget, which a check of light weight keeps none of (#2374). */
export type CheckHold = { reason: string; holds: 'all' | 'heavy' | 'budget'; wait?: boolean };
export type CheckLease = { id: string; signal: AbortSignal; release(): void };
/* again: a place in the queue claimed again once the node was back, which the server may have ended while it was away. */
/* begun: what the slot runs has started; a slot granted while a hold that waits held it back starts once that hold goes. */
type Pending = { options: SlotOptions; frame: CheckQueueRequest; stop: AbortController; state: 'queued' | 'running'; begun?: boolean; again?: boolean; resolve(lease: CheckLease): void; reject(reason: unknown): void; detach(): void };

/* Whether a check is light, as a check of types, style or named test files is (#2083). */
export const lightCheckOf = (options: Pick<SlotOptions, 'light' | 'weight'>): boolean => options.light ?? options.weight === 'light';

/* Whether a hold holds back a check with these options. */
function holdsBack(hold: CheckHold, options: SlotOptions): boolean {
  if (hold.holds === 'heavy') return !lightCheckOf(options);
  return hold.holds === 'all' || options.weight !== 'light';
}

const sameHolds = (a: readonly CheckHold[], b: readonly CheckHold[]): boolean =>
  a.length === b.length && a.every((hold, at) => hold.reason === b[at]!.reason && hold.holds === b[at]!.holds && Boolean(hold.wait) === Boolean(b[at]!.wait));

/* How long a refused check waits for the disk's look again. A full pass under way may take longer; the check is then refused
   as things stand. */
export const LOOK_AGAIN_MS = 60_000;

/* A connection that drops for a moment takes no lease with it (#1060): the leases wait as long as the server keeps them,
   and are claimed again once the node is back. One away longer loses them, and what runs under them stops. A place that
   still waits in the queue holds nothing on the machine: it waits through any time away, as the server restarting for
   its update is, and is claimed again as a new place once back (#2295). */
export class CheckClient {
  private connected = false;
  /* What holds new checks back now, in the order they came. */
  private holds: CheckHold[] = [];
  refusalChanged: (() => void) | undefined;
  /* The one that looks after the disk: asked before a check is refused, it may lift the refusal. */
  recheckRefusal: (() => Promise<void>) | undefined;
  /* How long a refused check waits for that look before it is refused all the same. */
  lookAgainMs = LOOK_AGAIN_MS;
  isOnline(): boolean { return this.connected; }
  /* Pending claims can be granted at any time. Aborted holders still own their slot during cleanup. */
  leaseIds(): string[] { return [...this.entries.keys()]; }
  /* Why heavy work, or with light a light check of light weight, is refused now. */
  refused(light = false): string | null { return this.refusalOf(light ? { light: true, weight: 'light' } : {}); }
  /* Refuse every check with all, and heavy work also with heavy, which is all when it is not given. */
  refuse(all: string | null, heavy: string | null = all): void {
    this.hold([...(heavy ? [{ reason: heavy, holds: 'heavy' as const }] : []), ...(all ? [{ reason: all, holds: 'all' as const }] : [])]);
  }
  /* Holds checks back by each of these, in their order: a check is refused with the first that holds it, and queued ones they
     hold back go. */
  hold(next: readonly CheckHold[]): void {
    if (sameHolds(next, this.holds)) return;
    this.holds = [...next];
    for (const [id, entry] of this.entries) {
      const why = entry.state === 'queued' ? this.refusalOf(entry.options) : null;
      if (why) { this.release(id); entry.reject(new Error(why)); }
    }
    for (const go of [...this.lifted]) go();
    this.refusalChanged?.();
  }
  /* What refuses a check now; a hold that waits refuses none: a check group still being stopped holds checks back, in line
     and new, until it is gone or its slot was freed (#2450). */
  private refusalOf(options: SlotOptions): string | null { return this.holds.find(hold => !hold.wait && holdsBack(hold, options))?.reason ?? null; }
  private waits(options: SlotOptions): boolean { return this.holds.some(hold => hold.wait && holdsBack(hold, options)); }
  /* What goes on once the holds change: checks that waited for a hold that waits. */
  private readonly lifted = new Set<() => void>();

  private holdsBack(options: SlotOptions): boolean { return this.holds.some(hold => holdsBack(hold, options)); }
  /* What a check held back goes through before it joins the line: a look at the disk that may lift a refusal, then the wait
     for a hold that waits (#2450). */
  private async beforeLine(options: SlotOptions): Promise<void> {
    if (this.refusalOf(options)) await this.lookAgain(options.signal);
    await this.untilLifted(options);
  }

  /* Waits while a hold that waits holds the check back, as long as the check is not called off. */
  private async untilLifted(options: SlotOptions): Promise<void> {
    while (this.waits(options)) {
      options.signal?.throwIfAborted();
      await new Promise<void>(resolve => {
        const go = () => { this.lifted.delete(go); options.signal?.removeEventListener('abort', go); resolve(); };
        this.lifted.add(go);
        options.signal?.addEventListener('abort', go, { once: true });
      });
    }
  }
  private readonly entries = new Map<string, Pending>();
  /* Releases that did not reach the server, retried when the socket reopens. */
  private readonly letGo = new Set<string>();
  private away: NodeJS.Timeout | undefined;
  private answerer: () => ((frame: CheckSwept) => boolean) | null = () => null;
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

  /* Asks the one that looks after the disk to look again, which may lift a refusal. The check waits for that look only so
     long, and not once it is called off: a look that does not end leaves the refusal as it is. */
  private async lookAgain(signal?: AbortSignal): Promise<void> {
    const look = this.recheckRefusal?.().catch(() => {});
    if (!look) return;
    let timer: NodeJS.Timeout | undefined, end: (() => void) | undefined;
    const over = new Promise<void>(resolve => {
      end = () => resolve();
      timer = setTimeout(end, this.lookAgainMs);
      timer.unref();
      signal?.addEventListener('abort', end, { once: true });
    });
    await Promise.race([look, over]);
    clearTimeout(timer);
    if (end) signal?.removeEventListener('abort', end);
  }

  async acquire(options: SlotOptions = {}): Promise<CheckLease> {
    options.signal?.throwIfAborted();
    if (this.holdsBack(options)) await this.beforeLine(options);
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
    entry.state = 'running';
    this.begin(reply.id, entry);
  }

  /* Starts what a granted slot runs, once no hold that waits holds it back: the slot stays the check's meanwhile (#2450). */
  private begin(id: string, entry: Pending): void {
    if (this.waits(entry.options)) {
      const go = () => {
        if (this.entries.get(id) === entry && this.waits(entry.options)) return;
        this.lifted.delete(go);
        if (this.entries.get(id) === entry) this.begin(id, entry);
      };
      this.lifted.add(go);
      return;
    }
    entry.begun = true; entry.detach();
    const signals = [entry.stop.signal, ...(entry.options.signal ? [entry.options.signal] : [])];
    entry.resolve({ id, signal: AbortSignal.any(signals), release: () => this.release(id) });
  }

  waiting(agentId: string, jobId?: string | null): boolean {
    return this.connected && [...this.entries.values()].some(entry => !entry.begun && entry.options.agentId === agentId && (!jobId || !entry.options.jobId || entry.options.jobId === jobId));
  }

  private position(id: string, entry: Pending, position: number): void {
    try { entry.options.onPosition?.(position); }
    catch (error) { this.release(id); entry.reject(error); }
  }

  /* How the node answers a sweep Operations asked for (#2450), by the connection it has then; with none, the ask finds
     no answer. */
  answerVia(transport: () => ((frame: CheckSwept) => boolean) | null): void { this.answerer = transport; }

  /* Operations ask for the slots whose processes are gone (#2450): those go now, and the answer names by label what went,
     what a command whose processes live keeps, and the node's own work, which no command's processes hold, with every lease
     and place still held, so the server frees what the node holds no more. */
  async sweep(request: string, sweep: () => Promise<{ freed: string[]; alive: string[] }> = sweepHolders): Promise<void> {
    const labelOf = (id: string) => this.entries.get(id)?.options.label ?? 'Heavy check';
    const before = new Map([...this.entries.keys()].map(id => [id, labelOf(id)]));
    const { freed, alive } = await sweep();
    const watched = new Set([...freed, ...alive]);
    const own = [...this.entries].filter(([id, entry]) => entry.begun && !watched.has(id)).map(([id]) => labelOf(id));
    try { this.answerer()?.({ type: 'check.swept', request, freed: freed.map(id => before.get(id) ?? 'Heavy check'), alive: alive.filter(id => this.entries.has(id)).map(labelOf), own, ids: this.leaseIds() }); }
    catch { /* The ask finds no answer, and frees nothing more on the server. */ }
  }

  /* Gives a held slot back to the machine's queue now, stopping what runs under it with why; what still cleans up after it
     holds the slot no more, and its own release later finds nothing to give back (#2450). */
  free(id: string, why: string): void {
    const entry = this.entries.get(id);
    if (!entry || entry.state !== 'running') return;
    entry.stop.abort(new SlotFreed(why));
    this.release(id);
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
    if (!entry.begun) { this.entries.delete(id); entry.reject(reason); }
  }
}
