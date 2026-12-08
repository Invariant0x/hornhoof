import { describe, expect, it } from 'vitest';
import type { Term } from '../src/db/net.js';
import { LEASE_MS, nextLeaseStep, type Clocks, type Held } from '../src/modules/keeper/lease.js';
import { LeaseProofs } from '../src/modules/keeper/proofs.js';
import { EMPTY_MS, NO_WINDOW, nextWatchStep, nextWindow, type Window } from '../src/modules/keeper/takeover-step.js';
import type { Route } from '../src/modules/link/relay.js';

/* #2449. The machine that leads, A, keeps its lease on proofs alone once another machine holds a copy: here with no copy
   named for its commits, so only the company's link proves it, and the relay's own word on who holds the company's name.
   Its link's tunnel is cut. The relay keeps the session it held for a while, then lets the name go. A copy, B, watches
   the whole time, with the best right to take the server it can have: the relay's record names it, and it hears nothing
   of A. Time is the test's, a step at a time, and every machine's clock is the same one. */

const A = 'a0'.repeat(16);
const B = 'b0'.repeat(16);
const TERM: Term = { number: 9, machine: A, split: false };
const A_CLIENT = `acme-${A.slice(0, 8)}-link`;
const B_CLIENT = `acme-${B.slice(0, 8)}-link`;
const STEP_MS = 250;
const clocks = (mono: number): Clocks => ({ wall: 1_000_000 + mono, mono });

type Relay = { state: 'held' | 'empty'; client: string | null; generation: number };
type Outage = {
  /* When A's tunnel is cut, and from then for how long the relay keeps its session, by the test's clock. */
  cut: number; keptMs: number;
  /* Whether A still reaches the relay's API while its tunnel is down. */
  reachesRelay: boolean;
  /* Whether A's questions at the link stall while its tunnel is down, as a tunnel the relay keeps does, rather than fail
     at once. Each is given up only once the probe's time is up, which this test's time does not reach. */
  stalls?: boolean;
  /* How long after A's look the relay's answer comes, by the test's clock; none: it never comes. Left out: at once. */
  answerAfterMs?: number | null;
};
type Run = { aLedUntil: number | null; bTook: number | null; overlap: number[] };

const answer = (relay: Relay): Route => ({
  known: true, ...relay, since: 0, relayStarted: 100, evictionBound: 30, sync: { state: 'on', copy: B, epoch: 2, generation: relay.generation, at: 1 },
});

/* Whatever answers have come by now are taken in. */
const settled = () => new Promise(resolve => setImmediate(resolve));

/* Runs both machines, a step at a time, until B leads or the time is up. */
async function run(o: Outage, untilMs: number): Promise<Run> {
  let now = 0;
  const relay: Relay = { state: 'held', client: A_CLIENT, generation: 5 };
  const tunnelUp = () => now < o.cut;
  /* Answers of the relay on their way to A: each says what the relay held when the look reached it. */
  const coming: { due: number; give: () => void }[] = [];
  const look = (): Promise<{ sent: Clocks; route: Route }> => {
    const answered = { sent: clocks(now), route: o.reachesRelay || tunnelUp() ? answer(relay) : ({ known: false, why: 'unreachable' } as const) };
    const after = o.answerAfterMs;
    if (after === undefined) return Promise.resolve(answered);
    return new Promise(resolve => void (after !== null && coming.push({ due: now + after, give: () => resolve(answered) })));
  };
  const proofs = new LeaseProofs({
    probe: async nonce => {
      if (!tunnelUp() && o.stalls) return new Promise<never>(() => {});
      if (!tunnelUp()) throw new Error('the tunnel is cut');
      return { machine: A, nonce };
    },
    beats: { answer: () => null, all: () => new Map() },
    others: () => [B], self: A, term: () => TERM, b: () => null, now: () => clocks(now),
    name: look,
    client: () => A_CLIENT,
  });
  void proofs.tick();
  await settled();
  let held: Held | null = { term: TERM, kind: 'normal', sent: clocks(0) };
  let last: Clocks | null = clocks(0);
  let window: Window = NO_WINDOW;
  const result: Run = { aLedUntil: null, bTook: null, overlap: [] };
  for (now = STEP_MS; now <= untilMs; now += STEP_MS) {
    /* The relay evicts A's session once it has kept it long enough. */
    if (now >= o.cut + o.keptMs && relay.state === 'held' && relay.client === A_CLIENT) relay.state = 'empty';
    for (const due of coming.filter(one => one.due <= now)) {
      coming.splice(coming.indexOf(due), 1);
      due.give();
    }
    /* A tick asks, as the keeper's own ticker does, without waiting for an answer that may not come this step. */
    void proofs.tick();
    await settled();
    if (held) {
      const step = nextLeaseStep({ now: clocks(now), last, held, maintenance: false, proof: proofs.proof(), ended: proofs.ended() });
      last = clocks(now);
      if (step.do === 'renew') held = { ...held, sent: step.sent };
      if (step.do === 'fence' || step.do === 'take') {
        result.aLedUntil = now;
        held = null;
      }
    }
    /* B looks at the relay each step, and has heard nothing of A since the tunnel was cut. */
    window = nextWindow(window, { sent: clocks(now), replied: now, route: answer(relay), health: { up: true, relayStarted: 100 } }, false);
    if (result.bTook === null) {
      const { action } = nextWatchStep({
        now, started: 0, window, held: relay.state === 'held', leader: A, heard: null, linkAnswered: Math.min(now, o.cut), syncBeat: Math.min(now, o.cut),
        record: { state: 'on', copy: B, epoch: 2, generation: relay.generation, at: 1 }, routeGeneration: relay.generation, self: B, ready: true, holds: false, ceo: null,
      }, false);
      /* B takes the server: it registers the name, which the relay lets through only while nobody holds it, and leads. */
      if (action.do === 'take' && relay.state === 'empty') {
        Object.assign(relay, { state: 'held', client: B_CLIENT, generation: relay.generation + 1 });
        result.bTook = now;
      }
    }
    if (held && result.bTook !== null) result.overlap.push(now);
    if (!held && result.bTook !== null) break;
  }
  return result;
}

describe("the one leader while the link's tunnel is cut and another machine may take the server (#2449)", () => {
  it('keeps A leading while the relay keeps its session and says so, and B takes the server only after A let go', async () => {
    const outage = { cut: 30_000, keptMs: 4 * LEASE_MS, reachesRelay: true };
    const done = await run(outage, 120_000);
    expect(done.overlap).toEqual([]);
    /* A led through the whole time the relay kept its session: a link answer alone lasts only a lease from the cut. */
    expect(done.aLedUntil).toBeGreaterThan(outage.cut + outage.keptMs);
    /* B waited for the name to be free long enough, from when A's session went, and A had let go by then. */
    expect(done.bTook).toBeGreaterThanOrEqual(outage.cut + outage.keptMs + EMPTY_MS);
    expect(done.aLedUntil).toBeLessThanOrEqual(done.bTook!);
  });

  /* The incident's own case: the questions at the link stall rather than fail, and the relay answers each look late,
     but within the time a look has. */
  it.each([
    ['answers at once', { cut: 30_000, keptMs: 4 * LEASE_MS, reachesRelay: true, stalls: true }],
    ['answers each look late', { cut: 30_000, keptMs: 4 * LEASE_MS, reachesRelay: true, stalls: true, answerAfterMs: 7 * STEP_MS }],
  ] as [string, Outage][])('keeps A leading while its tunnel stalls and the relay keeps its session and %s', async (_how, outage) => {
    const done = await run(outage, 120_000);
    expect(done.overlap).toEqual([]);
    expect(done.aLedUntil).toBeGreaterThan(outage.cut + outage.keptMs);
    expect(done.bTook).toBeGreaterThanOrEqual(outage.cut + outage.keptMs + EMPTY_MS);
    expect(done.aLedUntil).toBeLessThanOrEqual(done.bTook!);
  });

  const lost: [string, Outage][] = [
    ['A reaches nothing of the relay, which keeps its session a while', { cut: 30_000, keptMs: 4 * LEASE_MS, reachesRelay: false }],
    ['A reaches nothing of the relay, which lets the name go at once', { cut: 30_000, keptMs: 0, reachesRelay: false }],
    ['A reaches the relay, which lets the name go at once', { cut: 30_000, keptMs: 0, reachesRelay: true }],
  ];
  /* The relay's answer does not come, or comes later than a lease after A asked: A's lease ends as it did before. */
  const late: [string, Outage][] = [
    ["the relay's answer never comes", { cut: 30_000, keptMs: 4 * LEASE_MS, reachesRelay: true, answerAfterMs: null }],
    ["the relay's answer comes a lease after the look", { cut: 30_000, keptMs: 4 * LEASE_MS, reachesRelay: true, answerAfterMs: LEASE_MS }],
  ];
  it.each([...lost, ...late])('ends A within a lease of its last proof, before B can take the server, where %s', async (_how, outage) => {
    const done = await run(outage, 120_000);
    expect(done.overlap).toEqual([]);
    expect(done.aLedUntil).toBeLessThanOrEqual(outage.cut + LEASE_MS + STEP_MS);
    expect(done.bTook).toBeGreaterThanOrEqual(outage.cut + outage.keptMs + EMPTY_MS);
  });
});
