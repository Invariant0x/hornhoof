import type { Term } from '../../db/net.js';
import type { Route, SyncRecord } from '../link/relay.js';
import type { Stance } from './beats.js';
import { LEASE_MS, withinLease, type Clocks } from './lease.js';
import { TermShape } from './sql-words.js';

/* What the keepers decide when the machine that leads stops answering, each as a pure function of what the keeper
   saw: when a copy may take the company's name, when it asks the CEO instead, and how a keeper that led and holds no
   lease comes back in or follows. Every time here is of the keeper's clock that never jumps, in ms, unless it says
   otherwise. */

/* No beat from the leader, and no answer of it at the company's link, for this long. */
export const SILENT_MS = 20_000;
/* The company's name free at hornhoof.org for this long. */
export const EMPTY_MS = 12_000;
/* This long since hornhoof.org was first seen after it started. */
export const RELAY_BACK_MS = 25_000;
/* A poll's send to the next poll's reply: at this much the window starts over. */
export const GAP_MS = 3_000;
/* The leader's last beat that said it leads with its commits waiting for this copy is no older than this. */
export const SYNC_BEAT_MS = 100_000;
/* The copy commits wait for silent this long: a keeper that led goes by hornhoof.org instead. */
export const UNREACHED_MS = 3_000;
export const ASK_AGAIN_MS = 2_000;
/* A takeover's time for the name and the nonce. */
export const TAKE_MS = 30_000;
/* The CEO's word to go on from a copy holds this long. */
export const CEO_KEEP_MS = 600_000;
/* A link client kept running from a lease that ended runs on this long without a new term, a lease: then it stops. */
export const KEPT_MS = LEASE_MS;

/* One look at hornhoof.org: the route of the company's name and the relay's health. sent: when it went out. replied:
   when both answers were there. Null: no poll could be sent or answered this tick. */
export type Poll = { sent: Clocks; replied: number; route: Route; health: { up: boolean; relayStarted: number | null } } | null;

/* How long the company's name has been free in a row, as one keeper saw it. since: the first reply that said empty,
   null while the window is shut. generation: the route's, as last known. lastSent: when the last poll went out.
   relayStarted: the start of hornhoof.org's relay as it last said; relaySeen: when this keeper first saw that start. */
export type Window = { since: number | null; generation: number | null; lastSent: number | null; relayStarted: number | null; relaySeen: number | null };
export const NO_WINDOW: Window = { since: null, generation: null, lastSent: null, relayStarted: null, relaySeen: null };

/* The window after one more poll. It opens at the first reply that says the name is free, and starts over on anything
   that could hide a leader: no poll, a relay that is down, a route that cannot be told, a held name, another
   generation, a poll that came late, or a beat from the leader. A start of the relay not seen before counts as the
   relay just back, the first one too. */
export function nextWindow(w: Window, p: Poll, heardLeader: boolean): Window {
  if (!p) return { ...w, since: null };
  const started = p.health.relayStarted;
  const relaySeen = started !== null && started !== w.relayStarted ? p.replied : w.relaySeen;
  const route = p.route.known ? p.route : null;
  const late = w.lastSent !== null && p.replied - w.lastSent >= GAP_MS;
  const over = !p.health.up || !route || route.state === 'held' || (w.generation !== null && route.generation !== w.generation) || late || heardLeader;
  return { since: over ? null : (w.since ?? p.replied), generation: route ? route.generation : w.generation, lastSent: p.sent.mono, relayStarted: started ?? w.relayStarted, relaySeen };
}

export function windowOpenMs(w: Window, now: number): number {
  return w.since === null ? 0 : now - w.since;
}

export function relayBackMs(w: Window, now: number): number {
  return w.relaySeen === null ? 0 : now - w.relaySeen;
}

/* What a copy that watches the leader sees at one tick. started: when this watcher began. held: the last known route
   answer says the name is held. leader: the machine its copy follows. heard: the newest beat from the leader, either
   way. linkAnswered: the newest probe at the link the leader's machine answered. syncBeat: the newest beat from the
   leader that said it leads normally with its commits waiting for this machine. record: the relay's word on which
   copy holds every change. routeGeneration: the generation the route reports. ready: its copy holds every table and
   its database never led. holds: an update promise or a planned switch's offer holds. ceo: when the CEO said to go on
   from this copy. */
export type WatchSample = {
  now: number; started: number; window: Window; held: boolean; leader: string | null; heard: number | null; linkAnswered: number | null; syncBeat: number | null;
  record: SyncRecord | null; routeGeneration: number | null; self: string; ready: boolean; holds: boolean; ceo: number | null;
};
type WatchAction = { do: 'none' } | { do: 'take'; kind: 'takeover' | 'ceo' } | { do: 'ask' } | { do: 'unask' };

/* The copy takes the server over only when the leader has been silent both ways, the name free and the relay steady
   long enough, and the relay's record, at the route's generation, names this copy as the one that holds every
   confirmed change, as the leader's own beats said not long ago. With all but that last, it asks the CEO, who may
   say to go on from it; his word holds for ten minutes, and only while the leader was not heard after it. asked: its
   question stands. */
export function nextWatchStep(s: WatchSample, asked: boolean): { action: WatchAction; why: string } {
  const quiet = (why: string): { action: WatchAction; why: string } => ({ action: asked ? { do: 'unask' } : { do: 'none' }, why });
  if (!s.ready || s.holds || s.leader === null) return quiet('not watching');
  if (s.held) return quiet('the name is held');
  /* A watcher that just began has heard nothing yet, which is no silence. */
  if (s.now - Math.max(s.heard ?? s.started, s.started) < SILENT_MS) return quiet('heard the leader');
  if (s.now - Math.max(s.linkAnswered ?? s.started, s.started) < SILENT_MS) return quiet('the leader answers at the link');
  if (windowOpenMs(s.window, s.now) < EMPTY_MS || relayBackMs(s.window, s.now) < RELAY_BACK_MS) return { action: { do: 'none' }, why: 'window' };
  const named = s.record?.state === 'on' && s.record.copy === s.self && s.routeGeneration !== null && s.record.generation === s.routeGeneration;
  if (named && s.syncBeat !== null && s.now - s.syncBeat < SYNC_BEAT_MS) return { action: { do: 'take', kind: 'takeover' }, why: 'checks 1-5' };
  /* The CEO's word is for the leader as it was gone when he gave it: a leader heard since, by a beat or at the link,
     may have taken changes he never saw, so the word counts no more and he is asked again. */
  const since = Math.max(s.heard ?? -Infinity, s.linkAnswered ?? -Infinity);
  if (s.ceo !== null && s.ceo > since && s.now - s.ceo < CEO_KEEP_MS) return { action: { do: 'take', kind: 'ceo' }, why: 'the CEO said go on' };
  return { action: asked ? { do: 'none' } : { do: 'ask' }, why: 'may lack changes' };
}

/* What a leading keeper without a lease sees at one tick. needed: another machine holds a copy that finished, so a
   lease takes a proof. ownTerm: the term of its own database's state. latest: the highest term in any beat it heard
   and its own. b: the copy the relay's record names as holding every change at this keeper's generation, when it last
   answered and its newest answer. asked: when this keeper last asked b for its promise. route: the last known answer
   about the company's name, its client the maker of its generation, held or empty. registering: the generation it
   saw when it started its own registration. client: its own link client's id. tunnel: its link client runs. flag:
   its sync controller has a flag to lead under. gaveUp: the machine whose client registered the name last says now,
   in a beat, that it follows: it took the name and gave the server up. kept: its link client ran on from the lease
   that ended, with the registration it held then. The route's relayStarted is the start of the relay that answered it. */
export type EntrySample = {
  now: Clocks; needed: boolean; self: string; ownTerm: Term | null; latest: Term | null;
  b: { networkId: string; answered: number | null; answer: { stance: Stance; sent: Clocks } | null } | null;
  asked: number | null; window: Window;
  route: { state: 'held' | 'empty'; client: string | null; generation: number; sent: Clocks; relayStarted?: number } | null;
  registering: number | null; client: string; tunnel: boolean; flag: boolean; gaveUp: boolean;
  kept?: Kept | null;
};
/* The registration a keeper's own client held the company's name at while it led, as its sync controller last read it:
   the route's generation and the start of the relay. term: the term it held last. since: when the lease ended. */
export type Kept = { generation: number; relayStarted: number; term: Term; since: number };
type EntryAction =
  | { do: 'wait'; why: string } | { do: 'take'; sent: Clocks; term: Term } | { do: 'ask'; term: Term }
  | { do: 'register'; generation: number | null } | { do: 'stop' } | { do: 'follow' };

/* Whether a term stands above another: by its number, then by its machine. Any term stands above none. */
export function above(a: Term, b: Term | null): boolean {
  return b === null || a.number > b.number || (a.number === b.number && a.machine > b.machine);
}

/* How a keeper that led and holds no lease comes back in. It follows as soon as a machine says it leads under a
   higher term, or another machine's client holds the company's name. A name that is free and was registered last by
   another machine says nothing of who leads: that machine may lead with its client down for a moment, or may have
   given the server up. Until it says which, this keeper neither follows nor leads; once it says it follows, the name
   counts as free again. With its copy answering, the keeper leads again only on that copy's promise of the next term;
   with the copy silent, only through the relay's window, on a registration of its own at exactly the generation after
   the one it saw: its own name at any later generation proves nothing, since another machine may have registered
   between. */
export function nextEntryStep(s: EntrySample): EntryAction {
  const next = nextTerm(s);
  if (!s.needed) return { do: 'take', sent: s.now, term: next };
  const theirs = nameIsTheirs(s);
  const other = otherLeads(s, theirs);
  if (other) return other;
  if (s.kept) return keptStep(s, s.kept, next);
  if (theirs && !s.gaveUp) return { do: 'wait', why: 'the machine that took the name last' };
  const promised = promisedStep(s);
  if (promised) return promised;
  if (s.tunnel) return registeringStep(s, next);
  return copyStep(s, next) ?? windowStep(s, theirs);
}

type CopyAnswer = NonNullable<NonNullable<EntrySample['b']>['answer']>;

/* The term above any this keeper knows of, of its own machine. */
const nextTerm = (s: EntrySample): Term => ({ number: Math.max(s.ownTerm?.number ?? 0, s.latest?.number ?? 0) + 1, machine: s.self, split: false });

/* hornhoof.org names another machine's client as the maker of the name's registration. */
const nameIsTheirs = (s: EntrySample): boolean => s.route !== null && s.route.client !== null && s.route.client !== s.client;
type EntryRoute = NonNullable<EntrySample['route']>;

/* Another machine leads: it says so under a term above this keeper's, its client holds the name, or the copy says it
   leads. */
function otherLeads(s: EntrySample, theirs: boolean): EntryAction | null {
  if (s.latest && s.latest.machine !== s.self && above(s.latest, s.ownTerm)) return { do: 'follow' };
  if (theirs && s.route!.state === 'held') return { do: 'follow' };
  if (s.b?.answer?.stance.kind === 'lead') return { do: 'follow' };
  return null;
}

/* The copy's answer within a lease: its promise of the next term to this machine, which it then takes with its sync
   controller's flag and registers the name for without its client, or its word that it attempts itself. */
function promisedStep(s: EntrySample): EntryAction | null {
  const fresh = freshAnswer(s);
  if (!fresh) return null;
  const grant = grantIn(fresh, s);
  if (grant) return grantedStep(s, fresh.sent, grant);
  return fresh.stance.kind === 'attempting' ? { do: 'wait', why: 'B is attempting' } : null;
}

/* The copy's newest answer, while it is within a lease. */
function freshAnswer(s: EntrySample): CopyAnswer | null {
  const said = s.b?.answer ?? null;
  return said && withinLease(said.sent, s.now) ? said : null;
}

function grantedStep(s: EntrySample, sent: Clocks, grant: Term): EntryAction {
  if (s.flag) return { do: 'take', sent, term: grant };
  return s.tunnel ? { do: 'wait', why: 'the sync controller' } : { do: 'register', generation: s.route?.generation ?? null };
}

/* The term the copy promised: one of this machine's, not split, above the one its database stands under. */
function grantIn(fresh: CopyAnswer, s: EntrySample): Term | null {
  const promised = fresh.stance.kind === 'follow' ? fresh.stance.term : null;
  return promised && promised.machine === s.self && !promised.split && above(promised, s.ownTerm) ? promised : null;
}

/* With its client running: it leads on its own registration at exactly the generation after the one it saw, stops on
   its own name at any later one, and waits for it otherwise. */
function registeringStep(s: EntrySample, next: Term): EntryAction {
  const mine = ownRoute(s);
  if (mine && s.registering !== null && mine.generation === s.registering + 1) return s.flag ? { do: 'take', sent: mine.sent, term: next } : { do: 'wait', why: 'the sync controller' };
  if (mine && (s.registering === null || mine.generation > s.registering + 1)) return { do: 'stop' };
  return { do: 'wait', why: 'registering' };
}

const ownRoute = (s: EntrySample): EntryRoute | null => (s.route?.state === 'held' && s.route.client === s.client ? s.route : null);

/* A copy that answered of late is asked for its promise, again once a while has gone by. */
function copyStep(s: EntrySample, next: Term): EntryAction | null {
  if (!(s.b && s.b.answered !== null && s.now.mono - s.b.answered < UNREACHED_MS)) return null;
  return s.asked === null || s.now.mono - s.asked >= ASK_AGAIN_MS ? { do: 'ask', term: next } : { do: 'wait', why: 'asked B' };
}

/* With the copy silent, through the relay's window: the name is registered again once it is free, as its own or as
   that of a machine that gave the server up, and the window stood open long enough with the relay back for long enough. */
function windowStep(s: EntrySample, theirs: boolean): EntryAction {
  const free = s.route?.state === 'empty' && (s.route.client === s.client || (theirs && s.gaveUp));
  if (free && windowOpenMs(s.window, s.now.mono) >= EMPTY_MS && relayBackMs(s.window, s.now.mono) >= RELAY_BACK_MS) return { do: 'register', generation: s.route!.generation };
  return { do: 'wait', why: "the relay's window" };
}

const sameTerm = (a: Term | null, b: Term): boolean => a !== null && a.number === b.number && a.machine === b.machine && a.split === b.split;

/* A keeper whose link client ran on from its lease leads again on the registration it kept: hornhoof.org, asked after
   the lease ended, shows the name held by its own client at the very generation it held while it led, under the same
   start of the relay, and its database stands under the term it held last. Each registration of the name moves its
   generation on, and no other machine leads without one: a copy takes the server over, also on the CEO's word, only
   on a name that is free. So nobody led between the two terms. Anything else, and no new term within a lease, stops
   the client: from there the keeper comes back in as one whose client stopped. */
function keptStep(s: EntrySample, kept: Kept, next: Term): EntryAction {
  if (s.now.mono - kept.since >= KEPT_MS) return { do: 'stop' };
  const route = s.route;
  if (!route || route.sent.mono < kept.since || !withinLease(route.sent, s.now)) return { do: 'wait', why: 'hornhoof.org' };
  if (!heldAsKept(s, route, kept)) return { do: 'stop' };
  return s.flag ? { do: 'take', sent: route.sent, term: next } : { do: 'wait', why: 'the sync controller' };
}

const heldAsKept = (s: EntrySample, route: EntryRoute, kept: Kept): boolean =>
  route.state === 'held' && route.client === s.client && route.generation === kept.generation && route.relayStarted === kept.relayStarted && sameTerm(s.ownTerm, kept.term);

/* What a copy answers a keeper that asks it for the next term: it grants the term only to the machine whose term it
   follows, only a term of that machine above the one it follows, and never once it is taking the server itself. */
export function promiseAnswer(o: { asker: string; term: unknown; followed: Term | null; attempting: boolean }): { grant: Term } | { grant: null } {
  const asked = TermShape.safeParse(o.term);
  if (!asked.success || o.attempting || !o.followed) return { grant: null };
  const term = asked.data;
  if (term.machine !== o.asker || o.followed.machine !== o.asker || term.split !== o.followed.split || !above(term, o.followed)) return { grant: null };
  return { grant: term };
}
