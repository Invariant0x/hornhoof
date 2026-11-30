/* Whether the page can reach the server, and what it tells the person when it cannot (#1938). The server being away must never
   read as a page that is missing: a hop that is not Hornhoof answers 404 with a page of its own (the public link's relay does
   when no keeper holds the name), the front or the keeper answers 502 with no live server behind it, a restart refuses the
   browser's own request, and an update answers 503 "maintenance". Each tells the page the server is away, and the page asks
   it again with a growing wait until the server answers, then asks every screen to fetch what it shows anew, with no reload.
   It tells the person only once a second look in a row finds the server away, so one slow answer or one wrong page of a hop
   passes unseen; an update, which is the server's own word, it tells at once (#2262). */

import type { Away } from '@hornhoof/protocol/service-lines';
import { askAgainAfter } from './backoff';

export type { Away };
/* What the page knows of the server: nothing while it answers, or why it does not. The service road (service-state.ts) turns
   that into the window and the strip; no wait or countdown is told to the person. */
export type Link = { away: Away | null };

/* Puts fn in the set and gives back the way to take it out. */
export function joined(set: Set<() => void>, fn: () => void): () => void {
  set.add(fn);
  return () => void set.delete(fn);
}

type Said = { code?: unknown; reason?: unknown };

/* Hornhoof's own words in an answer, which every error of the server and of its front and keeper carries. A hop that is
   not Hornhoof has none. */
function saidIn(data: unknown): Said | null {
  const said = (data as { error?: Said } | null | undefined)?.error;
  return said && typeof said === 'object' && typeof said.code === 'string' ? said : null;
}

/* An answer in none of Hornhoof's words that says "not found" or "failed": it came from a hop in front of the server, not
   from it, since the server's own 404 and 500 always carry an error with a code. data is what the body said: null for no
   body, anything for a body that was read whole, and undefined for one that broke off, which says nothing of who sent it. */
export const fromAHop = (status: number, data: unknown): boolean => (status === 404 || status >= 500) && data !== undefined && saidIn(data) === null;

/* Whether an answer tells the server is away, and if it does, whether that is an update. */
export function awayOf(status: number, data: unknown): Away | null {
  const said = saidIn(data);
  if (!said) return fromAHop(status, data) ? 'lost' : null;
  if (said.reason === 'maintenance') return 'updating';
  /* The front or the keeper speaking for a server that is not there; a server's own refusal is not that. */
  return status >= 500 && (said.reason === 'starting' || said.reason === 'no_leader') ? 'lost' : null;
}

/* So many looks in a row find the server away before the person is told. */
const TOLD_AFTER = 2;
/* A look that does not answer within this is a look that failed. */
const LOOK_MS = 8_000;
/* A failed request is a reason to look, no more often than this: a hop that keeps answering wrong for one path while the
   server answers the look must not make the page look without end. */
const SUSPECT_EVERY_MS = 5_000;
/* What the server answers to anyone, signed in or not; an answer in its own words, 404 included, is the server. */
const LOOK_AT = '/api/build';

let link: Link = { away: null };
let phase: 'ok' | 'looking' | 'away' = 'ok';
let kind: Away = 'lost';
let tries = 0;
/* The looks in a row, up to now, that found the server away. */
let missed = 0;
let timer: ReturnType<typeof setTimeout> | null = null;
let lookedAt = Number.NEGATIVE_INFINITY;
/* The look on its way, if any, by its number: the answer of one that was given up for a newer look counts for nothing. */
let looks = 0;
const watchers = new Set<() => void>();
const returns = new Set<() => void>();

function publish(): void {
  const next: Link = { away: phase === 'away' ? kind : null };
  if (next.away === link.away) return;
  link = next;
  for (const watch of [...watchers]) watch();
}

/* What the server says to a look, or null when it says nothing the page can use. */
async function looked(): Promise<{ status: number; data: unknown } | null> {
  try {
    const res = await fetch(LOOK_AT, { cache: 'no-store', credentials: 'same-origin', signal: AbortSignal.timeout(LOOK_MS) });
    const text = await res.text();
    let data: unknown = null;
    try {
      data = text === '' ? null : JSON.parse(text);
    } catch {
      /* A page of a hop's own: no words of Hornhoof's, which awayOf reads as away. */
    }
    return { status: res.status, data };
  } catch {
    return null;
  }
}

function back(): void {
  const wasMissed = missed > 0;
  phase = 'ok';
  tries = 0;
  missed = 0;
  kind = 'lost';
  if (timer) clearTimeout(timer);
  timer = null;
  publish();
  /* What the screens asked while a look found no server may have been refused: they all ask again, told or not. A request
     that failed while the server answered the look says so by itself. */
  if (wasMissed) for (const done of [...returns]) done();
}

function wait(): void {
  if (timer) clearTimeout(timer);
  const ms = askAgainAfter(tries);
  tries++;
  timer = setTimeout(() => void look(), ms);
}

async function look(): Promise<void> {
  if (timer) clearTimeout(timer);
  timer = null;
  const mine = ++looks;
  const answer = await looked();
  if (mine !== looks) return;
  lookedAt = Date.now();
  const away = answer ? awayOf(answer.status, answer.data) : 'lost';
  if (away === null) return back();
  /* Once an update was heard of, the layer keeps saying so through the restart that follows it. */
  if (away === 'updating') kind = 'updating';
  missed++;
  if (kind === 'updating' || missed >= TOLD_AFTER) phase = 'away';
  wait();
  publish();
}

/* A request met no server: the browser's own request failed, or the answer was a hop's or the front's or the keeper's for a
   server that is not there, or a refusal for an update. The page first looks, so a request that failed alone, or a change
   refused while reads still go through, draws nothing, and neither does one look that fails. why: what the request
   heard, which the layer keeps saying through the restart that follows an update. */
function lost(why: Away = 'lost'): void {
  if (why === 'updating' && phase !== 'ok') {
    kind = 'updating';
    publish();
  }
  if (phase !== 'ok' || Date.now() - lookedAt < SUSPECT_EVERY_MS) return;
  if (why === 'updating') kind = 'updating';
  phase = 'looking';
  void look();
}

export const connection = {
  lost,
  /* The person asked to look now. */
  tryNow(): void {
    if (phase === 'ok') return;
    tries = 0;
    void look();
  },
  /* The server answered in its own way, as a stream that opened: the layer goes at once, and a look on its way counts
     for nothing. True when the screens heard of it, as after a look that found the server back. */
  answered(): boolean {
    if (phase === 'ok') return false;
    looks++;
    const told = missed > 0;
    back();
    return told;
  },
  /* Calls back each time the server answered again after the layer showed; the returned function stops it. */
  onBack: (fn: () => void): (() => void) => joined(returns, fn),
  subscribe: (fn: () => void): (() => void) => joined(watchers, fn),
  snapshot: (): Link => link,
  /* For a test: as it was before the page asked anything. */
  reset(): void {
    if (timer) clearTimeout(timer);
    timer = null;
    looks++;
    phase = 'ok';
    kind = 'lost';
    tries = 0;
    missed = 0;
    lookedAt = Number.NEGATIVE_INFINITY;
    publish();
  },
};
