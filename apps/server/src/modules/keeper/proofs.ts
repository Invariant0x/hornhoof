import { randomBytes } from 'node:crypto';
import type { Term } from '../../db/net.js';
import type { Route } from '../link/relay.js';
import type { Beats, Heard } from './beats.js';
import { LEASE_MS, withinLease, type Clocks } from './lease.js';
import type { RenewalProofSource } from './renew-trace.js';
import type { Sql } from './lease-store.js';
import { above } from './takeover-step.js';
import { Ticker } from './ticker.js';

/* What lets the machine that leads keep its lease once another machine holds a copy that finished: each second it
   proves anew that it is still the one the company's name leads to, that the copy its commits wait for still follows
   it, or that every other machine that holds the data does. With none of these for ten seconds its lease lapses, and
   with a sign that another machine leads it ends at once.
   The name leads here as long as this machine's own link client holds it at the relay: no other machine leads without
   registering the name, which the relay lets through only once nobody holds it, and only after it was free for a while
   (EMPTY_MS in takeover-step.ts), longer than a lease. So an answer at the link proves it, and so does the relay's own
   word that this machine's client holds the name, which comes through the relay's API and not through the link's
   tunnel: it is asked while the link does not answer, so a tunnel that stalls or is cut while the relay keeps its
   session ends no lease. Its word that another machine's client holds the name ends the lease at once (#2449). */

const EVERY_MS = 1000;
const PROBE_MS = 5000;
const MAX_PROBES = 6;
const LATE = Symbol('late');
/* The copy states of a machine whose copy finished at least once. */
const FINISHED = ['ready', 'remaking', 'stopped', 'saving'];

type ProbeAnswer = { machine: string; nonce: string } | null;
type ProbeRace = { ok: true; value: ProbeAnswer } | { ok: false } | typeof LATE;
type LinkMiss = 'idle' | 'asking' | 'silent' | 'timeout' | 'failed' | 'stale';
/* The relay's word on the company's name, and when the question went out; none where this keeper has no link to ask about. */
type NameAnswer = { sent: Clocks; route: Route } | null;
type NameMiss = 'free' | 'theirs' | 'unknown';

const LINK_MISS: Record<LinkMiss, string> = {
  idle: 'link not probed yet',
  asking: 'link probe in flight',
  silent: 'no answer from link probe',
  timeout: 'link probe timed out',
  failed: 'link probe failed',
  stale: 'link probe returned another nonce',
};

const NAME_MISS: Record<NameMiss, string> = {
  free: 'the relay says the name is free',
  theirs: "the relay names another machine's client",
  unknown: 'the relay does not answer',
};

/* Why the relay's word proves nothing, or null where it names this keeper's own client as the holder of the name. A
   keeper that does not know its own client cannot tell whose the name is. */
function nameMiss(seen: NonNullable<NameAnswer> | 'failed', own: string | null): NameMiss | null {
  const route = seen === 'failed' ? null : seen.route;
  if (!route?.known || own === null) return 'unknown';
  if (route.state !== 'held') return 'free';
  return route.client === own ? null : 'theirs';
}

/* Whether another live machine that holds the data has a copy that finished at least once, or is the machine the
   newest handover names as the leader before: that one holds a database that led. Until then a machine leads as one
   that keeps the data alone does, with no proof. */
export async function othersFinished(sql: Sql, networkId: string): Promise<boolean> {
  if (!(await knowsCopies(sql))) return false;
  const { rows } = await sql.query<{ there: boolean }>(
    `SELECT EXISTS (
       SELECT FROM machines m
        WHERE m.revoked_at IS NULL AND m.role = 'data' AND m.network_id IS NOT NULL AND m.network_id <> $1
          AND (m.copy_state = ANY($2::text[]) OR m.id = (SELECT h.from_machine_id FROM net.handovers h ORDER BY h.at DESC LIMIT 1))
     ) AS there`,
    [networkId, FINISHED],
  );
  return rows[0]?.there === true;
}

/* The network ids of every other machine that may come to lead, whatever its copy: each live machine that holds the
   data, and each one that held a copy and has not said it holds nothing now, though it was moved off the data. Its
   copy is still whole on it, and a machine cut off from this one hears of no change to its own row. One that was
   disconnected counts while the company's link has not taken its new key yet: the change waits for the relay, and
   until the relay takes it the key that machine knew still opens the link for it. One of them with no network id
   cannot be asked, so then there is no list at all: none, and nothing is proved by it. */
export async function otherHolders(sql: Sql, networkId: string): Promise<string[]> {
  if (!(await knowsCopies(sql))) return [];
  const { rows } = await sql.query<{ networkId: string | null }>(
    `SELECT m.network_id AS "networkId" FROM machines m
      WHERE m.network_id IS DISTINCT FROM $1
        AND ((m.revoked_at IS NULL AND m.role = 'data')
          OR (m.copy_state IS NOT NULL AND (m.revoked_at IS NULL OR EXISTS (SELECT FROM public_links l WHERE l.next_key_enc IS NOT NULL))))`,
    [networkId],
  );
  return rows.some(row => row.networkId === null) ? [] : rows.map(row => row.networkId!);
}

/* Whether this database knows of copies and handovers at all. A database of the build before the network has no copies
   to speak of, and none of the tables asked above. */
async function knowsCopies(sql: Sql): Promise<boolean> {
  const [known] = (await sql.query<{ there: boolean }>(HAS_COPIES)).rows;
  return known?.there === true;
}

const HAS_COPIES = `SELECT to_regclass('net.handovers') IS NOT NULL
  AND (SELECT count(*) FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'machines' AND column_name IN ('role', 'copy_state', 'network_id', 'revoked_at')) = 4 AS there`;

const sameTerm = (a: Term | null, b: Term | null): boolean => a !== null && b !== null && a.number === b.number && a.machine === b.machine && a.split === b.split;
const newer = (a: Clocks | null, b: Clocks | null): Clocks | null => (a && (!b || a.mono >= b.mono) ? a : b);

function follows(heard: Heard | null, term: Term | null): boolean {
  return heard?.beat.stance.kind === 'follow' && sameTerm(heard.beat.stance.term, term);
}

function copyFollows(heard: Heard | null, term: Term | null): Clocks | null {
  return follows(heard, term) ? heard!.sent : null;
}

/* The one sent first of them all; none when there are none, or when one is missing. */
function oldestOfAll(sent: (Clocks | null)[]): Clocks | null {
  const all = sent.filter(one => one !== null);
  if (all.length < sent.length || all.length === 0) return null;
  return all.reduce((oldest, one) => (one.mono < oldest.mono ? one : oldest));
}

function heardMiss(beat: Heard['beat'], term: Term | null): string {
  const name = beat.host.replace(/[\x00-\x1f\x7f]+/g, ' ').trim() || 'sync copy';
  if (beat.stance.kind !== 'follow') return `${name} stance is ${beat.stance.kind}`;
  return sameTerm(beat.stance.term, term) ? `no new beat from ${name}` : `${name} follows another term`;
}

function copyMiss(b: string | null, heard: Heard | null, term: Term | null): string {
  if (!b) return 'no sync copy named';
  return heard ? heardMiss(heard.beat, term) : 'no beat answer from sync copy';
}

/* What was asked, or what stands for it once ms have passed with no answer: a question that never settles holds up no
   later one. */
async function within<T, L>(asked: Promise<T>, ms: number, late: L): Promise<T | L> {
  let timer: NodeJS.Timeout | undefined;
  const lapsed = new Promise<L>(resolve => {
    timer = setTimeout(() => resolve(late), ms);
    timer.unref();
  });
  try {
    return await Promise.race([asked, lapsed]);
  } finally {
    clearTimeout(timer);
  }
}

function classifyMiss(said: ProbeRace, nonce: string): LinkMiss | null {
  if (said === LATE) return 'timeout';
  if (!said.ok) return 'failed';
  if (!said.value) return 'silent';
  return said.value.nonce === nonce ? null : 'stale';
}

type LeaseProofsOptions = {
  /* A request through the company's link for who holds the lease there, with a nonce of this keeper's. */
  probe: (nonce: string) => Promise<ProbeAnswer>;
  beats: Pick<Beats, 'answer' | 'all'>;
  /* The network ids of every other machine that may come to lead, as last read; none while that cannot be read. */
  others: () => string[];
  /* The copy the relay's record names, whichever generation it was stored at: the one a keeper without a lease asks. */
  recorded?: () => string | null;
  /* This keeper's own network id, and the term it leads under while it does. */
  self: string;
  term: () => Term | null;
  /* The copy the relay's record names as the one commits wait for, at this keeper's generation; none while it names none. */
  b: () => string | null;
  now?: () => Clocks;
  everyMs?: number;
  probeMs?: number;
  /* One look at who holds the company's name, through the relay's API, apart from the link; none without a link. */
  name?: () => Promise<NameAnswer>;
  /* The id this keeper's own link client goes by at the relay; none without a link. */
  client?: () => string | null;
};

export class LeaseProofs {
  private readonly ticks: Ticker;
  private inFlight = 0;
  private epoch = 0;
  private byLink: Clocks | null = null;
  private began: Clocks | null = null;
  private another = false;
  private linkMiss: LinkMiss = 'idle';
  private byName: Clocks | null = null;
  private naming = false;
  private nameWhy: NameMiss | null = null;
  private theirName = false;
  private missingSaid = '';
  private missingWall: number | null = null;
  private readonly clocks: () => Clocks;

  constructor(private readonly opts: LeaseProofsOptions) {
    this.clocks = opts.now ?? (() => ({ wall: Date.now(), mono: performance.now() }));
    this.ticks = new Ticker(() => this.tick(), opts.everyMs ?? EVERY_MS);
  }

  private everyMs(): number {
    return this.opts.everyMs ?? EVERY_MS;
  }

  private probeMs(): number {
    return this.opts.probeMs ?? PROBE_MS;
  }

  start(): void {
    this.ticks.start();
  }

  stop(): void {
    this.ticks.stop();
  }

  /* Lets a lease that stood before proofs were needed stand from when they began to be, while the first proof is
     asked for. */
  begin(): void {
    this.began = newer(this.clocks(), this.began);
  }

  /* One question at the company's link, and while the link does not answer, one at the relay about the name. */
  async tick(): Promise<void> {
    if (this.ticks.stopped) return;
    /* Read before this tick's own question at the link goes out. */
    const lags = this.lags();
    await Promise.all([this.askLink(), lags ? this.askName() : null]);
  }

  /* The link does not answer: it missed since its last answer, or a question of an earlier tick still waits for one. A
     tunnel that stalls answers nothing until the probe's time is up, which would leave the relay's word too little of
     the lease; so the relay is asked from the first tick the link lags (#2449). */
  private lags(): boolean {
    return this.linkMiss !== 'idle' || this.inFlight > 0;
  }

  /* Who answers at the company's link, with a nonce nobody could have kept an answer for. An answer of this machine
     proves the name still leads here as of when the question went out; one of another machine ends the lease. No
     answer in five seconds proves nothing. */
  private async askLink(): Promise<void> {
    if (this.inFlight >= MAX_PROBES) return;
    this.inFlight += 1;
    const epoch = this.epoch;
    const nonce = randomBytes(16).toString('base64url');
    const sent = this.clocks();
    try {
      const said = await this.raceProbe(nonce);
      if (this.ticks.stopped || epoch !== this.epoch) return;
      this.applyProbe(said, nonce, sent);
    } finally {
      this.inFlight -= 1;
    }
  }

  private raceProbe(nonce: string): Promise<ProbeRace> {
    const asked = this.opts.probe(nonce).then(value => ({ ok: true as const, value }), () => ({ ok: false as const }));
    return within(asked, this.probeMs(), LATE);
  }

  /* Who holds the company's name, as the relay says through its API. This keeper's own client proves the name leads
     here as of when the look went out, as an answer at the link does; another machine's client ends the lease, as that
     machine's answer at the link does; anything else proves nothing. One look at a time, which counts as failed once a
     question at the link would have. */
  private async askName(): Promise<void> {
    const look = this.opts.name;
    if (!look || this.naming) return;
    this.naming = true;
    const epoch = this.epoch;
    try {
      const seen = await within(look().catch((): 'failed' => 'failed'), this.probeMs(), 'failed' as const);
      if (!this.ticks.stopped && epoch === this.epoch) this.takeName(seen);
    } finally {
      this.naming = false;
    }
  }

  /* What the relay said of the name, or that it could not be asked; nothing where this keeper has no link. */
  private takeName(seen: NameAnswer | 'failed'): void {
    if (seen === null) return;
    this.nameWhy = nameMiss(seen, this.opts.client?.() ?? null);
    if (this.nameWhy === null && seen !== 'failed') this.byName = newer(seen.sent, this.byName);
    this.theirName ||= this.nameWhy === 'theirs';
  }

  /* A miss at the link newer than its last answer. The first after an answer asks the relay at once. */
  private recordMiss(miss: LinkMiss, sent: Clocks): void {
    if (this.byLink && sent.mono <= this.byLink.mono) return;
    const first = this.linkMiss === 'idle';
    this.linkMiss = miss;
    if (first) void this.askName();
  }

  private applyProbe(said: ProbeRace, nonce: string, sent: Clocks): void {
    const miss = classifyMiss(said, nonce);
    if (miss) return this.recordMiss(miss, sent);
    const answer = (said as { ok: true; value: NonNullable<ProbeAnswer> }).value;
    if (answer.machine !== this.opts.self) {
      this.another = true;
      return;
    }
    this.byLink = newer(sent, this.byLink);
    this.linkMiss = 'idle';
    this.nameWhy = null;
  }

  private copyProof(): Clocks | null {
    const b = this.opts.b();
    return b ? copyFollows(this.opts.beats.answer(b), this.opts.term()) : null;
  }

  /* When every other machine that holds the data last said it follows the term, by the oldest of their
     newest answers: each heard this keeper lead no earlier than that, so none takes the server within a lease from
     there. Whether the relay answers makes no difference to it. A machine whose newest beat, its own or an answer, says
     anything else has taken its word back. The copy the relay's record names, at this keeper's generation or another,
     is one of them, listed or not: the record lets it take over even when it was revoked while the relay could not be
     told, so this proof never asks less than the copy's own. This keeper itself, named by a record from before it led,
     is not asked. */
  private everyHolderProof(term = this.opts.term(), others = this.opts.others()): Clocks | null {
    const latest = this.opts.beats.all();
    const named = [this.opts.b(), this.opts.recorded?.() ?? null].filter((id): id is string => id !== null && id !== this.opts.self);
    const holders = new Set([...others, ...named]);
    return oldestOfAll([...holders].map(id => (follows(latest.get(id) ?? null, term) ? copyFollows(this.opts.beats.answer(id), term) : null)));
  }

  /* Whether every machine that may come to lead said within the last lease that it follows that term, so none of them
     can take the server now: the same word that renews a lease above. others: the machines that hold the data as the
     caller last read them, since a database that stands still gives no new list. A list with nobody on it says nothing. */
  allFollow(term: Term, others: string[]): boolean {
    const proof = others.length > 0 ? this.everyHolderProof(term, others) : null;
    return proof !== null && withinLease(proof, this.clocks());
  }

  /* When the newest proof was sent: a question at the link this machine itself answered, the relay's word that this
     machine's client holds the name, a beat whose answer from the copy commits wait for said it follows this keeper's
     term, the oldest of such answers from every other machine that holds the data, or when proofs first became needed
     under a standing lease. */
  proof(observe?: (source: RenewalProofSource) => void): Clocks | null {
    const copy = this.copyProof();
    const holders = this.everyHolderProof();
    const link = this.byLink;
    const name = this.byName;
    const grace = this.began;
    const proof = newer(newer(newer(newer(copy, holders), link), name), grace);
    if (!observe || !proof) return proof;
    // The first match also wins a tie when two proof sources share the very same clock.
    const candidates = [['sync_copy', copy], ['all_holders', holders], ['link', link], ['name', name], ['grace', grace]] as const;
    observe(candidates.find(([, clock]) => clock === proof)![0]);
    return proof;
  }

  private linkWhy(): string {
    if (this.linkMiss !== 'idle') return LINK_MISS[this.linkMiss];
    if (this.inFlight > 0) return LINK_MISS.asking;
    return this.byLink ? 'no new answer from link probe' : LINK_MISS.idle;
  }

  /* Why neither the link nor the named copy renewed the lease: what happened at the link, what the relay said of the
     name once it was asked, and why no beat from the named copy vouches for it. */
  missing(): string {
    const b = this.opts.b();
    const heard = b ? this.opts.beats.answer(b) : null;
    const name = this.nameWhy && this.lags() ? `; ${NAME_MISS[this.nameWhy]}` : '';
    return `${this.linkWhy()}${name}; ${copyMiss(b, heard, this.opts.term())}`;
  }

  private missingThresholdMs(): number {
    const every = this.everyMs();
    if (this.linkMiss !== 'idle') return (this.copyProof() ?? this.everyHolderProof()) ? 2 * every : every;
    return this.inFlight > 0 ? this.probeMs() + every : 2 * every;
  }

  private clearMissing(): void {
    this.missingSaid = '';
    this.missingWall = null;
  }

  private freshProof(lastWall: number): boolean {
    const proof = this.proof();
    return proof !== null && proof.wall > lastWall;
  }

  /* Says which proof is missing when a standing lease is genuinely unrenewed past the window a healthy in-flight probe
     needs; once for each reason, and forgotten again once a newer proof or renewal commits or the lease is taken anew. */
  reportMissing(untilWall: number, log: (line: string) => void): void {
    const lastWall = untilWall - LEASE_MS;
    if (this.missingWall !== null && lastWall > this.missingWall) this.clearMissing();
    if (this.freshProof(lastWall)) return this.clearMissing();
    /* The relay is asked, as it is only while the link does not answer, and has not answered since: its answer is part of
       why, or the proof. Once it said something, that is said, though the next look is out. */
    if (this.naming && this.nameWhy === null) return;
    if (this.clocks().wall - lastWall < this.missingThresholdMs()) return;
    this.sayMissing(lastWall, `Lease renewal skipped (missing proof: ${this.missing()}).`, log);
  }

  private sayMissing(lastWall: number, line: string, log: (line: string) => void): void {
    if (line === this.missingSaid) return;
    this.missingSaid = line;
    this.missingWall = lastWall;
    log(line);
  }

  /* Why the lease must end now, whatever its time: another machine answers at the company's link, the relay says
     another machine's client holds the company's name, or a machine says in a beat that it leads under a term above
     this keeper's. Null while none is so. */
  ended(term = this.opts.term()): string | null {
    if (this.another) return 'another machine answers at the link';
    if (this.theirName) return "another machine's client holds the company's name";
    if (!term) return null;
    for (const { beat } of this.opts.beats.all().values()) {
      if (beat.stance.kind === 'lead' && above(beat.stance.term, term)) return `${beat.host || 'another machine'} leads under term ${beat.stance.term.number}`;
    }
    return null;
  }

  /* Forgets the proofs and the sign that another machine answers: the keeper calls it at each take. */
  clear(): void {
    this.epoch += 1;
    this.byLink = null;
    this.began = null;
    this.another = false;
    this.linkMiss = 'idle';
    this.byName = null;
    this.nameWhy = null;
    this.theirName = false;
    this.clearMissing();
  }
}
