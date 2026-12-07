import { describe, expect, it } from 'vitest';
import { LeaseHolder, type LeaseHolderOptions } from '../src/modules/keeper/lease-holder.js';
import type { Flag } from '../src/modules/keeper/sync-step.js';
import { LEASE_MS, type Clocks } from '../src/modules/keeper/lease.js';
import { fakeLease } from './fake-lease.js';

const T0: Clocks = { wall: 1e12, mono: 5e3 };

/* A holder on clocks only the test moves, with what the updater says given by the test too. */
function holder(lease: ReturnType<typeof fakeLease> | null = fakeLease(), pruneEveryMs = 60_000, sync?: LeaseHolderOptions['sync']) {
  let now = T0;
  let busy: boolean | null = false;
  const lines: string[] = [];
  const ended: number[] = [];
  const h = new LeaseHolder({ lease, updaterBusy: () => busy, now: () => now, pruneEveryMs, log: line => lines.push(line), sync, onEnd: () => void ended.push(now.wall) });
  return {
    h, lines, lease, ended,
    /* Both clocks go on by the same time, as on a machine that neither sleeps nor has its clock set. */
    after: (ms: number) => { now = { wall: now.wall + ms, mono: now.mono + ms }; },
    clocks: (wall: number, mono: number) => { now = { wall: now.wall + wall, mono: now.mono + mono }; },
    updater: (says: boolean | null) => { busy = says; },
    methods: () => (lease?.calls ?? []).map(call => call.method),
  };
}

describe('the lease the keeper holds', () => {
  it('takes a term on its first tick, and leads once every fence is seen to hold', async () => {
    const k = holder();
    expect(k.h.mode()).toBe('read');
    await k.h.tick();
    expect(k.lease!.calls[0]).toEqual({ method: 'take', args: ['normal', new Date(T0.wall + LEASE_MS), 'alone'] });
    expect(k.h.mode()).toBe('read');
    await k.h.look();
    expect(k.h.mode()).toBe('lead');
    expect(k.h.term()).toEqual({ number: 1, machine: 'machine-a', split: false });
    expect(k.lines).toEqual(['This machine leads under term 1.']);
  });

  it('takes and renews nothing while the server is handed over, and a new term after', async () => {
    const lease = fakeLease();
    const said = { hold: false };
    let now = T0;
    const lines: string[] = [];
    const ended: number[] = [];
    const h = new LeaseHolder({ lease, updaterBusy: () => false, now: () => now, log: line => lines.push(line), hold: () => said.hold, onEnd: () => void ended.push(now.wall) });
    const after = (ms: number) => void (now = { wall: now.wall + ms, mono: now.mono + ms });
    await h.tick();
    await h.look();
    expect([h.mode(), h.term()?.number]).toEqual(['lead', 1]);
    /* The keeper that hands over ended the lease itself: this one lets go of it, and asks the database nothing. */
    said.hold = true;
    const asked = lease.calls.length;
    for (let ticks = 0; ticks < 5; ticks++) {
      after(1000);
      await h.tick();
    }
    expect([h.mode(), h.term(), lease.calls.length - asked, ended]).toEqual(['read', null, 0, []]);
    /* The switch was called off: the next tick takes the next term. */
    said.hold = false;
    after(1000);
    await h.tick();
    expect([h.mode(), h.term()?.number, lease.calls.at(-1)?.method]).toEqual(['lead', 2, 'take']);
    expect(lines).toEqual(['This machine leads under term 1.', 'This machine leads under term 2.']);
  });

  it('renews on every tick, each renewal good for ten seconds from when it was sent', async () => {
    const k = holder();
    await k.h.tick();
    await k.h.look();
    k.after(1000);
    await k.h.tick();
    expect(k.lease!.calls.at(-1)).toEqual({ method: 'renew', args: [{ number: 1, machine: 'machine-a', split: false }, 'normal', new Date(T0.wall + 1000 + LEASE_MS), false, 'alone'] });
    expect(k.h.mode()).toBe('lead');
  });

  it('does not lead while a fence does not hold, and says which, once', async () => {
    const k = holder(fakeLease({ problems: ['public.tasks has no journal trigger', 'max_prepared_transactions is 5, not 0'] }));
    await k.h.tick();
    await k.h.look();
    await k.h.look();
    expect(k.h.mode()).toBe('read');
    expect(k.lines).toContain('Hornhoof does not lead here until this is fixed: public.tasks has no journal trigger; max_prepared_transactions is 5, not 0.');
    expect(k.lines.filter(line => line.startsWith('Hornhoof does not lead'))).toHaveLength(1);
    k.lease!.problemsAre([]);
    await k.h.look();
    expect(k.h.mode()).toBe('lead');
  });

  it('lets its lease lapse when renewals do not commit, fences, and takes a new term', async () => {
    let commits = true;
    const k = holder(fakeLease({ renew: async () => commits }));
    await k.h.tick();
    await k.h.look();
    commits = false;
    for (let s = 0; s < 9; s++) {
      k.after(1000);
      await k.h.tick();
    }
    expect(k.h.mode()).toBe('lead');
    k.after(1000);
    await k.h.tick();
    expect(k.h.mode()).toBe('read');
    expect(k.h.term()).toBeNull();
    expect(k.methods().at(-1)).toBe('fence');
    expect(k.lines.at(-1)).toBe('The lease ended (no renewal for 10 s): the sessions of the app and the agents were ended, and Hornhoof only reads here until it takes a new term.');
    k.after(1000);
    await k.h.tick();
    expect(k.methods().at(-1)).toBe('take');
    expect(k.h.term()).toEqual({ number: 2, machine: 'machine-a', split: false });
  });

  it('fences on a tick that comes late on either clock, and on a clock set back', async () => {
    const late = holder();
    await late.h.tick();
    late.after(7000);
    await late.h.tick();
    expect(late.lines.at(-1)).toContain('The lease ended (a tick came 7 s after the one before)');
    const slept = holder();
    await slept.h.tick();
    slept.clocks(7000, 1000);
    await slept.h.tick();
    expect(slept.methods().at(-1)).toBe('fence');
    const back = holder();
    await back.h.tick();
    back.clocks(-2500, 1000);
    await back.h.tick();
    expect(back.lines.at(-1)).toContain('The lease ended (the clock went back 2.5 s)');
  });

  it('holds a maintenance lease while an update runs, ends the sessions as it begins, and goes back to a normal one', async () => {
    const k = holder();
    await k.h.tick();
    await k.h.look();
    k.updater(true);
    k.after(1000);
    await k.h.tick();
    expect(k.lease!.calls.at(-1)!.args.slice(1)).toEqual(['maintenance', new Date(T0.wall + 1000 + LEASE_MS), true, 'alone']);
    expect(k.h.mode()).toBe('maintenance');
    k.after(1000);
    await k.h.tick();
    expect(k.lease!.calls.at(-1)!.args[3]).toBe(false);
    /* A status that cannot be read says nothing: the maintenance goes on. */
    k.updater(null);
    k.after(1000);
    await k.h.tick();
    expect(k.h.mode()).toBe('maintenance');
    k.updater(false);
    k.after(1000);
    await k.h.tick();
    expect(k.lease!.calls.at(-1)!.args.slice(1)).toEqual(['normal', new Date(T0.wall + 4000 + LEASE_MS), false, 'alone']);
    expect(k.h.mode()).toBe('lead');
  });

  it('does not lead alone while another machine holds the data: its lease lapses, it says so once, and it leads again when that machine is gone', async () => {
    const k = holder();
    await k.h.tick();
    await k.h.look();
    expect(k.h.mode()).toBe('lead');

    k.lease!.othersHold(true);
    await k.h.guard();
    const before = k.methods().length;
    for (let second = 0; second < 11; second++) {
      k.after(1000);
      await k.h.tick();
      await k.h.guard();
    }
    /* Nothing is taken or renewed: the lease runs out, and is ended as any lease that lapsed. */
    expect(k.methods().slice(before)).toEqual(['fence']);
    expect(k.ended).toHaveLength(1);
    expect(k.h.mode()).toBe('read');
    expect(k.h.term()).toBeNull();
    expect(k.lines.filter(line => line === "Another machine holds the company's data, so this machine does not lead alone.")).toHaveLength(1);

    /* A read that fails keeps the last answer. */
    k.lease!.othersHold(null);
    await k.h.guard();
    k.after(1000);
    await k.h.tick();
    expect(k.h.mode()).toBe('read');

    k.lease!.othersHold(false);
    await k.h.guard();
    k.after(1000);
    await k.h.tick();
    k.after(1000);
    await k.h.tick();
    expect(k.h.mode()).toBe('lead');
    expect(k.h.term()).toEqual({ number: 2, machine: 'machine-a', split: false });
  });

  it('never leads without a lease store, and still says when an update has the company in maintenance', async () => {
    const k = holder(null);
    await k.h.tick();
    await k.h.look();
    expect(k.h.mode()).toBe('read');
    k.updater(true);
    await k.h.tick();
    expect(k.h.mode()).toBe('maintenance');
  });

  it('says once that it could not take a lease, and tries again on the next tick', async () => {
    let down = true;
    const k = holder(fakeLease({ take: async () => { if (down) throw new Error('the database is starting up'); return { number: 4, machine: 'machine-a', split: false }; } }));
    await k.h.tick();
    k.after(1000);
    await k.h.tick();
    expect(k.lines).toEqual(['Could not take a lease: the database is starting up.']);
    down = false;
    k.after(1000);
    await k.h.tick();
    expect(k.h.term()).toEqual({ number: 4, machine: 'machine-a', split: false });
  });

  it('prunes the journal each minute from its start, but not during an update', async () => {
    const k = holder(fakeLease(), 60_000);
    await k.h.tick();
    for (let s = 0; s < 59; s++) {
      k.after(1000);
      await k.h.tick();
    }
    expect(k.methods()).not.toContain('prune');
    k.after(1000);
    await k.h.tick();
    expect(k.methods().filter(method => method === 'prune')).toHaveLength(1);
    k.updater(true);
    for (let s = 0; s < 61; s++) {
      k.after(1000);
      await k.h.tick();
    }
    expect(k.methods().filter(method => method === 'prune')).toHaveLength(1);
  });

  it('takes and renews its lease under the flag the sync controller gives', async () => {
    const said = { flag: 'relay_off' as Flag, renew: true };
    const k = holder(fakeLease({ othersHoldData: true }), 60_000, { flag: () => said.flag, renew: () => said.renew });
    await k.h.guard();
    await k.h.tick();
    await k.h.look();
    /* Another machine holds the data too, and the relay knows this one alone holds the latest changes: it leads. */
    expect(k.lease!.calls.find(call => call.method === 'take')!.args[2]).toBe('relay_off');
    expect(k.h.mode()).toBe('lead');
    said.flag = 'copy';
    k.after(1000);
    await k.h.tick();
    expect(k.lease!.calls.at(-1)).toMatchObject({ method: 'renew' });
    expect(k.lease!.calls.at(-1)!.args[4]).toBe('copy');
    expect(k.h.mode()).toBe('lead');
    /* The controller says the machine is alone while another one is listed: that is no flag. */
    said.flag = 'alone';
    const before = k.lease!.calls.length;
    k.after(1000);
    await k.h.tick();
    expect(k.lease!.calls.slice(before).some(call => call.method === 'renew')).toBe(false);
    expect(k.h.mode()).toBe('read');
  });

  it('takes no lease without a flag, lets it lapse while renewing is stopped, and says when it ended', async () => {
    const said = { flag: null as Flag, renew: true };
    const k = holder(fakeLease(), 60_000, { flag: () => said.flag, renew: () => said.renew });
    await k.h.tick();
    await k.h.look();
    expect(k.methods()).not.toContain('take');
    expect(k.h.mode()).toBe('read');
    said.flag = 'copy';
    k.after(1000);
    await k.h.tick();
    expect(k.h.mode()).toBe('lead');
    /* A commit has waited long on a copy that cannot be dropped: no renewal, and the lease ends by itself. */
    said.renew = false;
    for (let seconds = 0; seconds < 12; seconds++) {
      k.after(1000);
      await k.h.tick();
    }
    expect(k.methods().filter(method => method === 'renew')).toEqual([]);
    expect(k.methods()).toContain('fence');
    expect(k.h.mode()).toBe('read');
    expect(k.ended).toHaveLength(1);
    /* Nothing is taken while it stays stopped, and a term is taken again once it lifts. */
    const takes = () => k.methods().filter(method => method === 'take').length;
    const before = takes();
    k.after(1000);
    await k.h.tick();
    expect(takes()).toBe(before);
    said.renew = true;
    k.after(1000);
    await k.h.tick();
    expect(takes()).toBe(before + 1);
  });
});

describe('a lease on a disk that writes slowly', () => {
  /* A holder whose disk measured the given fsync p99, and that is told whether another machine could lead now: one that
     holds a copy that finished. */
  function slowDisk(fsyncP99Ms: number | null, sole: boolean, lease = fakeLease()) {
    let now = T0;
    const lines: string[] = [];
    const ended: number[] = [];
    const said = { sole, fsyncP99Ms };
    const h = new LeaseHolder({
      lease, updaterBusy: () => false, now: () => now, log: line => lines.push(line), onEnd: () => void ended.push(now.wall),
      fsyncP99: () => said.fsyncP99Ms, sole: () => said.sole,
    });
    const after = (ms: number) => void (now = { wall: now.wall + ms, mono: now.mono + ms });
    const count = (method: string) => lease.calls.filter(call => call.method === method).length;
    return { h, lease, lines, ended, said, after, count };
  }

  it('keeps the lease and the sessions of the only machine that could lead through late ticks and slow renewals', async () => {
    let commits = true;
    const k = slowDisk(2949, true, fakeLease({ renew: async () => commits }));
    await k.h.tick();
    await k.h.look();
    expect(k.h.mode()).toBe('lead');
    /* Each tick waits on the disk: the renewal sent at the one before commits, and the next comes 6.3 s after. */
    for (let ticks = 0; ticks < 5; ticks++) {
      k.after(6300);
      await k.h.tick();
      expect([ticks, k.h.mode(), k.h.term()?.number]).toEqual([ticks, 'lead', 1]);
    }
    /* One renewal ran out of time on the disk, and the next tick comes 8 s after: the lease still stands. */
    commits = false;
    k.after(1000);
    await k.h.tick();
    commits = true;
    k.after(8000);
    await k.h.tick();
    expect([k.h.mode(), k.h.term()?.number, k.count('fence'), k.count('endSessions'), k.ended]).toEqual(['lead', 1, 0, 0, []]);
    expect(k.lines.filter(line => line.startsWith('The lease ended'))).toEqual([]);
  });

  it('still fences where another machine holds a copy that finished, on a tick later than a slow disk explains', async () => {
    const k = slowDisk(2949, false);
    await k.h.tick();
    await k.h.look();
    /* 8 s between two ticks is what three statements at their time on this disk may take: the lease holds. */
    k.after(8000);
    await k.h.tick();
    expect([k.h.mode(), k.count('fence')]).toEqual(['lead', 0]);
    /* A tick 9.5 s late is no slow disk: the connection was lost, and the lease ends as before. */
    k.after(9500);
    await k.h.tick();
    expect([k.h.mode(), k.count('fence'), k.ended.length]).toEqual(['read', 1, 1]);
    expect(k.lines.at(-1)).toContain('The lease ended (a tick came 9.5 s after the one before)');
  });

  it('fences a late tick as before where the disk is fast and another machine holds a copy that finished', async () => {
    const k = slowDisk(30, false);
    await k.h.tick();
    k.after(7000);
    await k.h.tick();
    expect(k.lines.at(-1)).toContain('The lease ended (a tick came 7 s after the one before)');
  });

  it('ends a lease that lapsed even on the only machine that could lead, since the database no longer holds it', async () => {
    let commits = true;
    const k = slowDisk(2949, true, fakeLease({ renew: async () => commits }));
    await k.h.tick();
    await k.h.look();
    commits = false;
    for (let s = 0; s < 10; s++) {
      k.after(1000);
      await k.h.tick();
    }
    expect([k.h.mode(), k.count('fence'), k.lines.at(-1)]).toEqual(['read', 1, expect.stringContaining('The lease ended (no renewal for 10 s)')]);
  });
});

describe('a renewal that waits on a busy database', () => {
  /* A holder where another machine could lead, on a disk of the given fsync p99, that has just taken its lease, which
     took it takeMs. A renewal commits at once, or, while the database hangs, runs out of all the time it was given, by
     the test's clocks; during: what the clocks pass while one renewal is waited for that then commits; before: what they
     pass once, after a tick began and before it asks its renewal, as a keeper that stalls. asked: when each renewal was
     asked, from when the take was, and the time it was given. */
  async function leading(fsyncP99Ms: number | null, takeMs = 0) {
    let now = T0;
    const lines: string[] = [];
    const endedAt: number[] = [];
    const asked: [at: number, allowedMs: number | undefined][] = [];
    const db = { hangs: false, during: null as [wall: number, mono: number] | null, before: null as number | null };
    const since = () => now.mono - T0.mono;
    const clocks = (wall: number, mono: number) => void (now = { wall: now.wall + wall, mono: now.mono + mono });
    const after = (ms: number) => clocks(ms, ms);
    const lease = fakeLease({
      take: async () => {
        after(takeMs);
        return { number: 1, machine: 'machine-a', split: false };
      },
      renew: async allowedMs => {
        asked.push([since(), allowedMs]);
        if (db.during) {
          clocks(...db.during);
          db.during = null;
        }
        if (!db.hangs) return true;
        after(allowedMs!);
        throw new Error('Query read timeout');
      },
    });
    /* A tick reads the disk's p99 after it began and before it asks: where a stall before the renewal is put. */
    const p99 = () => {
      if (db.before !== null) after(db.before);
      db.before = null;
      return fsyncP99Ms;
    };
    const h = new LeaseHolder({ lease, updaterBusy: () => false, now: () => now, log: line => lines.push(line), onEnd: () => void endedAt.push(since()), fsyncP99: p99 });
    await h.tick();
    await h.look();
    /* The next tick, that long after the clocks of now. */
    const tickAfter = async (ms: number) => {
      after(ms);
      await h.tick();
    };
    const fences = () => lease.calls.filter(call => call.method === 'fence').length;
    return { h, db, lines, endedAt, asked, since, clocks, after, tickAfter, fences };
  }

  /* What the keepers wrote on 2026-11-30 and 2026-12-06 (#2196): a renewal ran out of the time the disk gave it while the
     lease still stood, and the one sent after it waited behind its commit for the row and then for its own. A renewal is
     given all that its lease has left, whatever the disk, and keeps the lease once it commits within it. */
  it('gives a renewal all that its lease has left, whatever the disk, and keeps the lease when it commits within it', async () => {
    const k = await leading(1130);
    k.db.during = [8500, 8500];
    await k.tickAfter(1000);
    expect(k.asked).toEqual([[1000, 9000]]);
    expect([k.since(), k.h.mode(), k.h.standing()!.until]).toEqual([9500, 'lead', T0.wall + 1000 + LEASE_MS]);
    await k.tickAfter(1000);
    expect([k.h.mode(), k.asked.length, k.fences()]).toEqual(['lead', 2, 0]);
    expect(k.lines.filter(line => line.startsWith('Could not renew') || line.startsWith('The lease ended'))).toEqual([]);
  });

  /* The clocks went apart before the renewal was asked: the lease ends first on the one that went further, and the renewal
     is given no more than that one leaves it. */
  it.each([
    ['the monotonic clock went further', 200, 1000],
    ['the wall clock went further', 1000, 200],
  ])('gives a renewal no more than its lease has left on either clock, when %s', async (_, wall, mono) => {
    const k = await leading(null);
    k.clocks(wall, mono);
    await k.h.tick();
    expect(k.asked).toEqual([[mono, LEASE_MS - Math.max(wall, mono)]]);
  });

  it.each([
    ['a quick disk', null],
    ['a slow disk', 2949],
  ] as const)('leaves once the lease ran out when its one renewal gets no answer within it: %s', async (_name, fsyncP99Ms) => {
    const k = await leading(fsyncP99Ms);
    k.db.hangs = true;
    await k.tickAfter(1000);
    /* The renewal was waited for until the lease ended, whatever the disk, and no other went meanwhile: nobody leads from
       then on, and the tick after it ends the lease a second after it ran out. */
    expect([k.since(), k.h.mode(), k.h.term(), k.fences()]).toEqual([10_000, 'read', null, 0]);
    await k.tickAfter(1000);
    expect(k.asked).toEqual([[1000, 9000]]);
    expect([k.fences(), k.endedAt]).toEqual([1, [11_000]]);
    expect(k.lines.at(-1)).toContain('The lease ended (no renewal for 10 s)');
  });

  it('counts no wait for its take as a late tick', async () => {
    const k = await leading(null, 5000);
    await k.tickAfter(2000);
    expect([k.h.mode(), k.h.term()?.number, k.fences(), k.asked]).toEqual(['lead', 1, 0, [[7000, 3000]]]);
  });

  /* Only the statement's own wait moves where the next tick counts from: the keeper stalled before it asked. */
  it('still sees a stall before the renewal is asked, as before', async () => {
    const k = await leading(null);
    k.db.before = 6300;
    await k.tickAfter(1000);
    expect([k.fences(), k.h.mode(), k.asked]).toEqual([0, 'lead', [[7300, 2700]]]);
    await k.tickAfter(1000);
    expect([k.fences(), k.h.mode()]).toEqual([1, 'read']);
    expect(k.lines.at(-1)).toContain('The lease ended (a tick came 7.3 s after the one before)');
  });

  /* A keeper that stalled to or past the end of its lease before it asked: the database could still take a renewal its own
     clock allows, as after the monotonic clock ran on alone, and a zero budget is never sent. */
  it.each([9000, 9500])('asks no renewal once the lease it would renew ran out (%d ms stall), and ends it at the next tick', async beforeMs => {
    const k = await leading(null);
    k.db.before = beforeMs;
    await k.tickAfter(1000);
    expect([k.asked, k.h.mode(), k.fences()]).toEqual([[], 'read', 0]);
    await k.tickAfter(1000);
    expect([k.fences(), k.endedAt]).toEqual([1, [2000 + beforeMs]]);
  });

  it.each([
    ['a machine that slept', 7000, 200, 'a tick came 7.8 s after the one before'],
    ['a clock set back', -2500, 200, 'the clock went back 1.5 s'],
  ])('still sees %s while a renewal was waited for', async (_name, wall, mono, why) => {
    const k = await leading(null);
    k.db.during = [wall, mono];
    await k.tickAfter(1000);
    expect(k.fences()).toBe(0);
    await k.tickAfter(1000);
    expect([k.fences(), k.h.mode()]).toEqual([1, 'read']);
    expect(k.lines.at(-1)).toContain(`The lease ended (${why})`);
  });
});

describe('a lease that takes a proof', () => {
  /* A holder that is told whether a proof is needed, which one it has, why its lease must end, and what lets it take one. */
  function proving() {
    const lease = fakeLease();
    let now = T0;
    const lines: string[] = [];
    const ended: number[] = [];
    const said = {
      needed: true as boolean | null, proof: null as Clocks | null, ended: null as string | null,
      entry: null as { sent: Clocks; term: { number: number; machine: string; split: boolean } } | null, cleared: 0,
    };
    const h = new LeaseHolder({
      lease, updaterBusy: () => false, now: () => now, log: line => lines.push(line), onEnd: () => void ended.push(now.wall),
      proofs: { needed: () => said.needed, proof: () => said.proof, ended: () => said.ended, entry: () => said.entry, clear: () => void (said.cleared += 1) },
    });
    const after = (ms: number) => void (now = { wall: now.wall + ms, mono: now.mono + ms });
    const count = (method: string) => lease.calls.filter(call => call.method === method).length;
    return { h, lease, lines, ended, said, after, count, now: () => now };
  }

  it('takes nothing before it knows whether a proof is needed', async () => {
    const p = proving();
    p.said.needed = null;
    await p.h.tick();
    expect(p.count('take')).toBe(0);
    /* With none needed it leads as a machine that keeps the data alone: a term of its own at once, a renewal each tick. */
    p.said.needed = false;
    await p.h.tick();
    p.after(1000);
    await p.h.tick();
    expect([p.count('take'), p.count('renew'), p.said.cleared]).toEqual([1, 1, 1]);
  });

  it('takes a lease only on what lets it come back in, under that term', async () => {
    const p = proving();
    for (let ticks = 0; ticks < 3; ticks++) {
      await p.h.tick();
      p.after(1000);
    }
    expect(p.count('take')).toBe(0);
    const sent = { wall: p.now().wall - 400, mono: p.now().mono - 400 };
    p.said.entry = { sent, term: { number: 8, machine: 'machine-a', split: false } };
    await p.h.tick();
    /* The term its copy promised, counted from when the ask went out; the proofs from before are forgotten. */
    expect(p.lease.calls.find(call => call.method === 'take')!.args).toEqual(['normal', new Date(sent.wall + LEASE_MS), 'alone', { number: 8, machine: 'machine-a', split: false }]);
    expect([p.h.term()?.number, p.said.cleared]).toEqual([8, 1]);
  });

  it('renews only on a proof sent after its last renewal, and fences ten seconds after the last', async () => {
    const p = proving();
    p.said.needed = false;
    await p.h.tick();
    await p.h.look();
    p.said.needed = true;
    /* No proof: no renewal. */
    p.after(1000);
    await p.h.tick();
    expect(p.count('renew')).toBe(0);
    /* A proof sent half a second ago: the lease stands ten seconds from then. */
    p.after(1000);
    const proof = { wall: p.now().wall - 500, mono: p.now().mono - 500 };
    p.said.proof = proof;
    await p.h.tick();
    expect(p.lease.calls.at(-1)).toMatchObject({ method: 'renew', args: [{ number: 1 }, 'normal', new Date(proof.wall + LEASE_MS), false, 'alone'] });
    /* The same proof again gives nothing new. */
    p.after(1000);
    await p.h.tick();
    expect(p.count('renew')).toBe(1);
    expect(p.h.mode()).toBe('lead');
    /* Ten seconds after it was sent, with no newer one, the lease ends. */
    for (let s = 0; s < 9 && p.ended.length === 0; s++) {
      p.after(1000);
      await p.h.tick();
    }
    expect([p.ended.length, p.count('fence'), p.h.mode(), p.lines.at(-1)]).toEqual([1, 1, 'read', expect.stringContaining('The lease ended (no renewal for 10 s)')]);
    expect(p.ended[0]! - proof.wall).toBeGreaterThanOrEqual(LEASE_MS);
    expect(p.ended[0]! - proof.wall).toBeLessThan(LEASE_MS + 1000);
  });

  it('ends its lease at once on a sign that another machine leads', async () => {
    const p = proving();
    p.said.needed = false;
    await p.h.tick();
    await p.h.look();
    p.said.needed = true;
    p.after(1000);
    p.said.proof = p.now();
    p.said.ended = 'another machine answers at the link';
    await p.h.tick();
    expect([p.count('fence'), p.ended.length, p.h.mode(), p.h.term()]).toEqual([1, 1, 'read', null]);
    expect(p.lines.at(-1)).toContain('The lease ended (another machine answers at the link)');
    /* Holding none, the sign ends nothing more. */
    p.after(1000);
    await p.h.tick();
    expect(p.count('fence')).toBe(1);
  });

  it('says when its disk is full, and ends its lease although the fence cannot be written', async () => {
    const full = Object.assign(new Error('could not extend file: No space left on device'), { code: '53100' });
    const lease = fakeLease({ renew: () => Promise.reject(full) });
    let now = T0;
    const ended: number[] = [];
    const h = new LeaseHolder({ lease, updaterBusy: () => false, now: () => now, log: () => undefined, onEnd: () => void ended.push(now.wall) });
    const after = (ms: number) => void (now = { wall: now.wall + ms, mono: now.mono + ms });
    await h.tick();
    expect(h.full()).toBe(false);
    lease.fence = () => Promise.reject(full);
    for (let s = 0; s < 11 && ended.length === 0; s++) {
      after(1000);
      await h.tick();
    }
    /* Ten seconds of renewals that could not be written: the lease is over, and whoever asks hears why. */
    expect([ended.length, h.mode(), h.full()]).toEqual([1, 'read', true]);
  });
});

describe('a lease whose database does not answer in time', () => {
  const TIMEOUT = new Error('Query read timeout');
  const KEPT_LINE = 'The lease is kept past its time, since the database did not answer its renewal in time (Query read timeout), and no other machine could lead. Nothing is written until a renewal commits.';

  /* A holder whose renewals the test answers, leading, with a database that has gone silent for three leases while no
     other machine could lead. */
  async function silent() {
    const said = { renew: (): Promise<boolean> => Promise.reject(TIMEOUT), rival: false, sync: true, flag: 'alone' as Flag, lateMs: false };
    const lease = fakeLease({ renew: () => said.renew() });
    let now = T0;
    const lines: string[] = [];
    const ended: number[] = [];
    const h = new LeaseHolder({
      lease, updaterBusy: () => false, now: () => now, log: line => lines.push(line), onEnd: () => void ended.push(now.wall),
      sync: { flag: () => said.flag, renew: () => said.sync }, sole: () => !said.lateMs, noRival: () => (said.rival ? null : 'no other machine could lead'),
    });
    const tick = async (ms = 1000): Promise<void> => {
      now = { wall: now.wall + ms, mono: now.mono + ms };
      await h.tick();
    };
    await h.tick();
    await h.look();
    for (let s = 0; s < (3 * LEASE_MS) / 1000; s++) await tick();
    return { h, lease, lines, ended, said, tick, now: () => now, count: (method: string) => lease.calls.filter(call => call.method === method).length };
  }

  it('stands past its time under the same term while no other machine can lead, says so once, and is renewed as one its keeper kept', async () => {
    const k = await silent();
    expect([k.h.mode(), k.h.term()?.number, k.h.standing()?.until, k.ended, k.count('fence'), k.count('take')]).toEqual(['lead', 1, T0.wall + LEASE_MS, [], 0, 1]);
    expect(k.lines.filter(line => line.startsWith('The lease is kept'))).toEqual([KEPT_LINE]);
    /* Every renewal asked past the time says the lease is a kept one: only so may the database bring it back. */
    expect(k.lease.calls.at(-1)).toMatchObject({ method: 'renew', args: [{ number: 1 }, 'normal', new Date(k.now().wall + LEASE_MS), false, 'alone', 'kept'] });
    k.said.renew = () => Promise.resolve(true);
    await k.tick();
    expect([k.h.mode(), k.h.standing()?.until, k.count('fence')]).toEqual(['lead', k.now().wall + LEASE_MS, 0]);
    /* Within its time again, it is asked as any lease. */
    await k.tick();
    expect(k.lease.calls.at(-1)!.args).toHaveLength(5);
    /* The next silence is said anew. */
    k.said.renew = () => Promise.reject(TIMEOUT);
    for (let s = 0; s < (2 * LEASE_MS) / 1000; s++) await k.tick();
    expect(k.lines.filter(line => line.startsWith('The lease is kept'))).toEqual([KEPT_LINE, KEPT_LINE]);
  });

  it('takes a statement cancelled for its time for silence too', async () => {
    const k = await silent();
    k.said.renew = () => Promise.reject(Object.assign(new Error('canceling statement due to statement timeout'), { code: '57014' }));
    for (let s = 0; s < LEASE_MS / 1000; s++) await k.tick();
    expect([k.h.mode(), k.h.term()?.number, k.count('fence')]).toEqual(['lead', 1, 0]);
  });

  const ends: [string, (said: Awaited<ReturnType<typeof silent>>['said']) => void][] = [
    ['another machine may lead', said => void (said.rival = true)],
    ['the sync controller says not to renew', said => void (said.sync = false)],
    ['there is no flag to lead under', said => void (said.flag = null)],
    ['the database says the lease is no longer this one', said => void (said.renew = () => Promise.resolve(false))],
    ['the database refuses the renewal', said => void (said.renew = () => Promise.reject(Object.assign(new Error('could not extend file: No space left on device'), { code: '53100' })))],
  ];

  it.each(ends)('ends it as soon as %s', async (_what, change) => {
    const k = await silent();
    change(k.said);
    /* An answer of the database is heard at the renewal that gets it, and the tick after that ends the lease. */
    for (let ticks = 0; ticks < 2 && k.count('fence') === 0; ticks++) await k.tick();
    expect([k.h.mode(), k.h.term(), k.h.standing(), k.count('fence'), k.ended.length]).toEqual(['read', null, null, 1, 1]);
    expect(k.lines.at(-1)).toContain('The lease ended (no renewal for 10 s)');
  });

  it('ends it on a late tick where another machine could lead by its silence', async () => {
    const k = await silent();
    k.said.lateMs = true;
    await k.tick(20_000);
    expect([k.h.mode(), k.count('fence'), k.lines.at(-1)]).toEqual(['read', 1, expect.stringContaining('The lease ended (a tick came 20 s after the one before)')]);
  });
});

describe('the setting a session commits under, which net.assert_lease needs to be on', () => {
  const FILE = { setting: 'local', source: 'configuration file' };

  it('puts it right when the server gives local, says what it found, and leads', async () => {
    const k = holder(fakeLease({ commit: FILE }));
    await k.h.tick();
    await k.h.look();
    expect(k.methods()).toEqual(['take', 'problems', 'commitSetting', 'commitOn', 'commitSetting']);
    expect(k.h.mode()).toBe('lead');
    expect(k.lines).toContain('A session that sets no commit setting got "local" here, from the configuration file, and the fence lets a commit through only under "on": the keeper set it on and reloaded.');
    /* Right now, it asks no more than the one question. */
    await k.h.look();
    expect(k.methods().slice(5)).toEqual(['problems', 'commitSetting']);
  });

  it('does not lead on a setting it cannot change, and says where it stands, once', async () => {
    const k = holder(fakeLease({ commit: { setting: 'off', source: 'command line' } }));
    await k.h.tick();
    await k.h.look();
    await k.h.look();
    expect(k.methods()).not.toContain('commitOn');
    expect(k.h.mode()).toBe('read');
    const said = k.lines.filter(line => line.startsWith('Hornhoof does not lead'));
    expect(said).toEqual(['Hornhoof does not lead here until this is fixed: synchronous_commit is "off" for a session that sets none (the command line), and the fence lets a commit through only under "on".']);
  });

  it('does not lead while the setting stays local after the keeper set it on, and tries again once a minute has passed', async () => {
    const k = holder(fakeLease({ commit: { ...FILE, stuck: true } }));
    await k.h.tick();
    await k.h.look();
    expect(k.h.mode()).toBe('read');
    const asked = () => k.methods().filter(method => method === 'commitOn').length;
    expect(asked()).toBe(1);
    k.after(10_000);
    await k.h.look();
    expect(asked()).toBe(1);
    k.after(60_000);
    await k.h.look();
    expect(asked()).toBe(2);
  });

  it('leads again once the setting is on', async () => {
    const k = holder(fakeLease({ commit: { setting: 'off', source: 'database' } }));
    await k.h.tick();
    await k.h.look();
    expect(k.h.mode()).toBe('read');
    k.lease!.commitIs('on');
    await k.h.look();
    expect(k.h.mode()).toBe('lead');
  });

  it('holds what it knew when the database does not tell now', async () => {
    const k = holder(fakeLease({ commitFails: true }));
    await k.h.tick();
    await k.h.look();
    expect(k.h.mode()).toBe('lead');
    expect(k.methods()).not.toContain('commitOn');
  });
});
