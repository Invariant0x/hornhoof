import { mkdtempSync, rmSync } from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { loadConfig } from '../src/config.js';
import type { Term } from '../src/db/net.js';
import type { Beat, Heard } from '../src/modules/keeper/beats.js';
import { Keeper, type KeeperOptions } from '../src/modules/keeper/keeper.js';
import type { Clocks } from '../src/modules/keeper/lease.js';
import { LEASE_MS } from '../src/modules/keeper/lease.js';
import { LeaseProofs, otherHolders, othersFinished } from '../src/modules/keeper/proofs.js';
import { fakeLease } from './fake-lease.js';
import { createTestSql, ownDatabases, TEST_SECRET } from './helpers.js';

/* One test writes machines and handovers with nothing behind them, which a truncate does not undo. */
ownDatabases();

const A = 'a0'.repeat(16);
const B = 'b0'.repeat(16);
const C = 'c0'.repeat(16);
const TERM: Term = { number: 7, machine: A, split: false };
const clocks = (mono: number): Clocks => ({ wall: 1_000_000 + mono, mono });

/* The leading keeper A, with a link whose answer the test sets, the beats it heard, and a clock the test moves. */
function proofs() {
  const said = { now: 1000, link: 'self' as 'self' | 'other' | 'stale' | 'silent' | 'throws', term: TERM as Term | null, b: B as string | null, recorded: null as string | null, others: [] as string[] };
  const answers = new Map<string, Heard>();
  const lasts = new Map<string, Heard>();
  const nonces: string[] = [];
  const it = new LeaseProofs({
    probe: async nonce => {
      nonces.push(nonce);
      if (said.link === 'throws') throw new Error('no route');
      if (said.link === 'silent') return null;
      return { machine: said.link === 'other' ? B : A, nonce: said.link === 'stale' ? 'n'.repeat(22) : nonce };
    },
    beats: { answer: id => answers.get(id) ?? null, all: () => lasts },
    self: A, term: () => said.term, b: () => said.b, recorded: () => said.recorded, others: () => said.others, now: () => clocks(said.now),
  });
  const beat = (machine: string, stance: Beat['stance'], host = 'mac'): Beat => ({ machine, host, stance, number: 2, reach: null, ready: true, full: false });
  /* The copy's answer to a beat this keeper sent at that moment. */
  const answer = (machine: string, stance: Beat['stance'], sentAt: number, host?: string) => {
    const heard = { beat: beat(machine, stance, host), at: sentAt + 50, sent: clocks(sentAt) };
    answers.set(machine, heard);
    lasts.set(machine, heard);
  };
  const hears = (machine: string, stance: Beat['stance'], host?: string) => void lasts.set(machine, { beat: beat(machine, stance, host), at: said.now, sent: null });
  return { it, said, nonces, answer, hears };
}

describe('the proofs a leader keeps its lease by', () => {
  it('proves by the link', async () => {
    const p = proofs();
    expect([p.it.proof(), p.it.ended()]).toEqual([null, null]);
    await p.it.tick();
    /* This machine answered its own nonce: the name led here when the question went out. */
    expect(p.it.proof()).toEqual(clocks(1000));
    expect(p.nonces[0]).toMatch(/^[A-Za-z0-9_-]{22}$/);
    /* Each question has a nonce of its own, and the newest answer counts. */
    p.said.now = 2000;
    await p.it.tick();
    expect([p.it.proof(), new Set(p.nonces).size]).toEqual([clocks(2000), 2]);
    /* An answer with another nonce, none at all, and a question that failed prove nothing. */
    for (const link of ['stale', 'silent', 'throws'] as const) {
      p.said.link = link;
      p.said.now += 1000;
      await p.it.tick();
      expect([link, p.it.proof(), p.it.ended()]).toEqual([link, clocks(2000), null]);
    }
  });

  it('proves by B', () => {
    const p = proofs();
    p.answer(B, { kind: 'follow', term: TERM }, 900);
    expect(p.it.proof()).toEqual(clocks(900));
    /* The same from a copy the relay's record does not name proves nothing. */
    p.said.b = C;
    expect(p.it.proof()).toBeNull();
    p.answer(C, { kind: 'follow', term: TERM }, 950);
    expect(p.it.proof()).toEqual(clocks(950));
    p.said.b = null;
    expect(p.it.proof()).toBeNull();
    /* Following an older term, or none, or attempting, it vouches for nothing. */
    p.said.b = B;
    for (const stance of [{ kind: 'follow', term: { ...TERM, number: 6 } }, { kind: 'follow', term: null }, { kind: 'attempting' }] as Beat['stance'][]) {
      p.answer(B, stance, 1000);
      expect(p.it.proof(), JSON.stringify(stance)).toBeNull();
    }
    /* With no lease there is no term to vouch for. */
    p.answer(B, { kind: 'follow', term: TERM }, 1100);
    p.said.term = null;
    expect([p.it.proof(), p.it.ended()]).toEqual([null, null]);
  });

  it('tells whether every machine that may lead said within a lease that it follows a term, by the list it is asked about', () => {
    const p = proofs();
    const follow: Beat['stance'] = { kind: 'follow', term: TERM };
    p.said.b = null;
    p.answer(B, follow, 900);
    p.answer(C, follow, 950);
    expect([p.it.allFollow(TERM, [B, C]), p.it.allFollow({ ...TERM, number: 8 }, [B, C]), p.it.allFollow(TERM, [B, C, 'd0'.repeat(16)])]).toEqual([true, false, false]);
    /* A list with nobody on it says nothing, whatever the copy the record names says. */
    p.said.b = B;
    expect(p.it.allFollow(TERM, [])).toBe(false);
    /* The copy the record names is one of them, listed or not. */
    p.said.recorded = 'd0'.repeat(16);
    expect(p.it.allFollow(TERM, [B, C])).toBe(false);
    p.said.recorded = null;
    /* The oldest of the answers counts, and for no longer than a lease. */
    p.said.now = 900 + LEASE_MS - 1;
    expect(p.it.allFollow(TERM, [B, C])).toBe(true);
    p.said.now = 900 + LEASE_MS;
    expect(p.it.allFollow(TERM, [B, C])).toBe(false);
  });

  it('proves by every other machine that holds the data, as of the oldest of their newest answers', () => {
    const p = proofs();
    p.said.b = null;
    const follow: Beat['stance'] = { kind: 'follow', term: TERM };
    /* With no other machine known, nobody has said anything. */
    p.answer(B, follow, 900);
    expect(p.it.proof()).toBeNull();
    /* One that has answered nothing keeps the others' word from proving anything. */
    p.said.others = [B, C];
    expect(p.it.proof()).toBeNull();
    p.answer(C, follow, 950);
    expect(p.it.proof()).toEqual(clocks(900));
    p.answer(B, follow, 1200);
    expect(p.it.proof()).toEqual(clocks(950));
    const otherwise: Beat['stance'][] = [
      { kind: 'follow', term: { ...TERM, number: 6 } }, { kind: 'follow', term: null }, { kind: 'attempting' },
      { kind: 'idle', term: TERM }, { kind: 'handing', to: A }, { kind: 'lead', term: TERM, lease: 'normal', sync: null, until: 0 },
      /* The same number of another machine's term, or of another split, is another term. */
      { kind: 'follow', term: { ...TERM, machine: C } }, { kind: 'follow', term: { ...TERM, split: !TERM.split } },
    ];
    for (const stance of otherwise) {
      p.answer(C, stance, 1300);
      expect(p.it.proof(), JSON.stringify(stance)).toBeNull();
    }
    p.answer(C, follow, 1300);
    expect(p.it.proof()).toEqual(clocks(1200));
    /* A newer beat of its own that says otherwise takes its word back; one that follows still counts the answer. */
    p.hears(C, { kind: 'attempting' });
    expect(p.it.proof()).toBeNull();
    p.hears(C, follow);
    expect(p.it.proof()).toEqual(clocks(1200));
    p.hears(C, { kind: 'follow', term: { ...TERM, number: 8 } });
    expect(p.it.proof()).toBeNull();
    p.hears(C, follow);
    /* A beat it sent itself is no answer: it does not say when it heard this keeper. */
    p.said.others = [B, C, 'd0'.repeat(16)];
    p.hears('d0'.repeat(16), follow);
    expect(p.it.proof()).toBeNull();
    p.said.others = [B, C];
    p.said.term = null;
    expect(p.it.proof()).toBeNull();
  });

  it('asks the copy the relay names too, though the list of machines that hold the data has it no more', () => {
    const p = proofs();
    const follow: Beat['stance'] = { kind: 'follow', term: TERM };
    /* B, revoked while the relay could not change its record, is still the copy it names, and the record lets it take
       over: the others following prove nothing while it is silent. */
    p.said.b = B;
    p.said.others = [C];
    p.answer(C, follow, 900);
    expect(p.it.proof()).toBeNull();
    p.answer(B, follow, 950);
    expect(p.it.proof()).toEqual(clocks(950));
  });

  it("asks the copy the relay's record names at another generation too, but never this keeper itself", () => {
    const p = proofs();
    const follow: Beat['stance'] = { kind: 'follow', term: TERM };
    /* B, named by a record stored at another generation, may still come to lead: C following proves nothing alone. */
    p.said.b = null;
    p.said.recorded = B;
    p.said.others = [C];
    p.answer(C, follow, 900);
    expect(p.it.proof()).toBeNull();
    p.answer(B, follow, 950);
    expect(p.it.proof()).toEqual(clocks(900));
    /* A record from before this keeper led names this keeper itself: it does not wait for its own answer. */
    p.said.recorded = A;
    p.answer(B, { kind: 'attempting' }, 1000);
    expect(p.it.proof()).toEqual(clocks(900));
  });

  it('writes no missing-proof line while every other machine that holds the data vouches each second', async () => {
    const p = proofs();
    const lines: string[] = [];
    p.said.b = null;
    p.said.others = [B];
    p.said.link = 'throws';
    p.said.now = 2000;
    await p.it.tick();
    p.answer(B, { kind: 'follow', term: TERM }, 2000);
    p.said.now = 3000;
    p.it.reportMissing(clocks(2000).wall + LEASE_MS, line => void lines.push(line));
    expect(lines).toEqual([]);
    p.said.now = 4000;
    p.it.reportMissing(clocks(2000).wall + LEASE_MS, line => void lines.push(line));
    expect(lines).toEqual(['Lease renewal skipped (missing proof: link probe failed; no sync copy named).']);
  });

  it('takes the newer of the two', async () => {
    const p = proofs();
    p.answer(B, { kind: 'follow', term: TERM }, 1500);
    await p.it.tick();
    expect(p.it.proof()).toEqual(clocks(1500));
    p.said.now = 2000;
    await p.it.tick();
    expect(p.it.proof()).toEqual(clocks(2000));
  });

  it('ends when another machine answers at the link', async () => {
    const p = proofs();
    await p.it.tick();
    p.said.link = 'other';
    p.said.now = 2000;
    await p.it.tick();
    expect(p.it.ended()).toBe('another machine answers at the link');
    /* The keeper forgets both at each take. */
    p.it.clear();
    expect([p.it.ended(), p.it.proof()]).toEqual([null, null]);
  });

  it('ends when a beat says lead under a higher term', () => {
    const p = proofs();
    p.hears(B, { kind: 'lead', term: { number: 8, machine: B, split: false }, lease: 'normal', sync: null, until: 0 }, 'studio');
    expect(p.it.ended()).toBe('studio leads under term 8');
    /* A term that is not above its own ends nothing, nor does a machine that only follows or would lead. */
    const quiet: Beat['stance'][] = [
      { kind: 'lead', term: { number: 7, machine: A, split: false }, lease: 'normal', sync: null, until: 0 }, { kind: 'lead', term: { number: 6, machine: B, split: false }, lease: 'normal', sync: null, until: 0 },
      { kind: 'follow', term: { number: 9, machine: B, split: false } }, { kind: 'idle', term: { number: 9, machine: B, split: false } }, { kind: 'attempting' },
    ];
    for (const stance of quiet) {
      p.hears(B, stance);
      expect(p.it.ended(), JSON.stringify(stance)).toBeNull();
    }
    /* At the same number the machine decides. */
    p.hears(C, { kind: 'lead', term: { number: 7, machine: C, split: false }, lease: 'normal', sync: null, until: 0 }, '');
    expect(p.it.ended()).toBe('another machine leads under term 7');
  });

  it('names the missing proof once per reason, and forgets it when a fresh proof arrives', async () => {
    const p = proofs();
    const lines: string[] = [];
    const log = (line: string) => void lines.push(line);

    /* Standing lease renewed at mono 1000: nothing missing before a full tick passes. */
    p.said.b = null;
    p.it.begin();
    expect(p.it.proof()).toEqual(clocks(1000));
    p.it.reportMissing(clocks(1000).wall + LEASE_MS, log);
    expect(lines).toEqual([]);

    /* Silent link and no sync copy named: logged once, not repeated on the next tick. */
    p.said.link = 'silent';
    p.said.now = 2000;
    await p.it.tick();
    p.it.reportMissing(clocks(1000).wall + LEASE_MS, log);
    p.said.now = 3000;
    p.it.reportMissing(clocks(1000).wall + LEASE_MS, log);
    expect(lines).toEqual(['Lease renewal skipped (missing proof: no answer from link probe; no sync copy named).']);

    /* Different link and copy reasons each surface when they change. */
    p.said.b = B;
    p.said.link = 'throws';
    await p.it.tick();
    p.it.reportMissing(clocks(1000).wall + LEASE_MS, log);
    expect(lines.at(-1)).toBe('Lease renewal skipped (missing proof: link probe failed; no beat answer from sync copy).');

    p.said.link = 'stale';
    p.answer(B, { kind: 'attempting' }, 2500);
    await p.it.tick();
    p.it.reportMissing(clocks(1000).wall + LEASE_MS, log);
    expect(lines.at(-1)).toBe('Lease renewal skipped (missing proof: link probe returned another nonce; mac stance is attempting).');

    p.answer(B, { kind: 'follow', term: { ...TERM, number: 6 } }, 2600);
    p.it.reportMissing(clocks(1000).wall + LEASE_MS, log);
    expect(lines.at(-1)).toBe('Lease renewal skipped (missing proof: link probe returned another nonce; mac follows another term).');

    /* Once a fresh proof arrives, the warning resets and can fire again on a later outage. */
    p.said.link = 'self';
    p.said.now = 4000;
    await p.it.tick();
    p.it.reportMissing(clocks(1000).wall + LEASE_MS, log);
    p.said.now = 6000;
    p.answer(B, { kind: 'follow', term: TERM }, 3500);
    p.it.reportMissing(clocks(4000).wall + LEASE_MS, log);
    expect(lines.at(-1)).toBe('Lease renewal skipped (missing proof: no new answer from link probe; no new beat from mac).');

    p.answer(B, { kind: 'follow', term: TERM }, 3500, '');
    p.it.reportMissing(clocks(4000).wall + LEASE_MS, log);
    expect(lines.at(-1)).toBe('Lease renewal skipped (missing proof: no new answer from link probe; no new beat from sync copy).');
  });

  it('waits up to five seconds for a slow probe and records a timeout past that', async () => {
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    let delayMs = 3500;
    const it = new LeaseProofs({
      probe: nonce => new Promise(resolve => setTimeout(() => resolve({ machine: A, nonce }), delayMs)),
      beats: { answer: () => null, all: () => new Map() },
      self: A, term: () => TERM, b: () => null, others: () => [],
      now: () => ({ wall: Date.now(), mono: performance.now() }),
    });
    const first = it.tick();
    expect(it.missing()).toBe('link probe in flight; no sync copy named');
    await vi.advanceTimersByTimeAsync(3500);
    await first;
    expect(it.proof()).not.toBeNull();

    delayMs = 5500;
    const second = it.tick();
    await vi.advanceTimersByTimeAsync(5000);
    await second;
    expect(it.missing()).toBe('link probe timed out; no sync copy named');
    await vi.advanceTimersByTimeAsync(500);
  });

  it('ignores an answer to a probe sent before a new take so it proves nothing for the new lease', async () => {
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    const it = new LeaseProofs({
      probe: nonce => new Promise(resolve => setTimeout(() => resolve({ machine: A, nonce }), 1500)),
      beats: { answer: () => null, all: () => new Map() },
      self: A, term: () => TERM, b: () => null, others: () => [],
      now: () => ({ wall: Date.now(), mono: performance.now() }),
    });
    const old = it.tick();
    await vi.advanceTimersByTimeAsync(500);
    it.clear();
    await vi.advanceTimersByTimeAsync(1500);
    await old;
    expect(it.proof()).toBeNull();
  });

  it('ignores another machine answer to a probe sent before a new take so it does not end the new lease', async () => {
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    const it = new LeaseProofs({
      probe: nonce => new Promise(resolve => setTimeout(() => resolve({ machine: B, nonce }), 1500)),
      beats: { answer: () => null, all: () => new Map() },
      self: A, term: () => TERM, b: () => null, others: () => [],
      now: () => ({ wall: Date.now(), mono: performance.now() }),
    });
    const old = it.tick();
    await vi.advanceTimersByTimeAsync(500);
    it.clear();
    await vi.advanceTimersByTimeAsync(1500);
    await old;
    expect(it.ended()).toBeNull();
  });

  it('keeps linkMiss idle when an older probe times out after a newer probe already answered', async () => {
    vi.useFakeTimers();
    onTestFinished(() => void vi.useRealTimers());
    let call = 0;
    const it = new LeaseProofs({
      probe: nonce =>
        new Promise(resolve => {
          const idx = call++;
          if (idx === 0) return;
          setTimeout(() => resolve({ machine: A, nonce }), 500);
        }),
      beats: { answer: () => null, all: () => new Map() },
      self: A, term: () => TERM, b: () => null, others: () => [],
      now: () => ({ wall: Date.now(), mono: performance.now() }),
    });
    const dropped = it.tick();
    await vi.advanceTimersByTimeAsync(1000);
    const newer = it.tick();
    await vi.advanceTimersByTimeAsync(500);
    await newer;
    await vi.advanceTimersByTimeAsync(3500);
    await dropped;
    expect(it.missing()).toBe('no new answer from link probe; no sync copy named');
  });

  it('writes no missing-proof line when the link fails while the named sync copy vouches each second', async () => {
    const p = proofs();
    const lines: string[] = [];
    const log = (line: string) => void lines.push(line);

    p.said.link = 'throws';
    p.said.now = 2000;
    await p.it.tick();
    p.answer(B, { kind: 'follow', term: TERM }, 2000);
    p.said.now = 3000;
    p.it.reportMissing(clocks(2000).wall + LEASE_MS, log);
    expect(lines).toEqual([]);

    p.said.now = 4000;
    p.it.reportMissing(clocks(2000).wall + LEASE_MS, log);
    expect(lines).toEqual(['Lease renewal skipped (missing proof: link probe failed; no new beat from mac).']);
  });
});

describe('whether a lease takes a proof', () => {
  it('needs one once another machine holds a copy that finished, or led before', async () => {
    const { sql } = await createTestSql();
    await sql.query('SET session_replication_role = replica');
    const company = '0f0f0f0f-0000-4000-8000-00000000000c';
    const person = '0f0f0f0f-0000-4000-8000-00000000000d';
    const row = async (id: string, networkId: string | null, more: { role?: string | null; copy?: string | null; revoked?: boolean } = {}) =>
      sql.query(
        `INSERT INTO machines (id, company_id, person_id, machine_key, hostname, role, network_id, copy_state, revoked_at)
         VALUES ($1, $2, $3, $4, 'm', $5, $6, $7, ${more.revoked ? 'now()' : 'NULL'})
         ON CONFLICT (id) DO UPDATE SET role = EXCLUDED.role, copy_state = EXCLUDED.copy_state, revoked_at = EXCLUDED.revoked_at`,
        [id, company, person, `key-${id}`, more.role === undefined ? 'data' : more.role, networkId, more.copy ?? null],
      );
    const [own, other] = ['0f0f0f0f-0000-4000-8000-0000000000a1', '0f0f0f0f-0000-4000-8000-0000000000b1'];
    await row(own, A, { copy: 'ready' });
    /* Alone, its own row counts for nothing. */
    expect([await othersFinished(sql, A), await otherHolders(sql, A)]).toEqual([false, []]);
    /* A copy still being made needs none; one that finished once does, whatever became of it since. */
    for (const [copy, needed] of [[null, false], ['making', false], ['ready', true], ['remaking', true], ['stopped', true], ['saving', true]] as const) {
      await row(other, B, { copy });
      expect([copy, await othersFinished(sql, A), await otherHolders(sql, A)]).toEqual([copy, needed, [B]]);
    }
    /* A machine that no longer holds the data needs no proof. One that held a copy and has not said it holds nothing now
       may still come to lead all the same, so it is asked: one moved off the data... */
    await row(other, B, { copy: 'ready', role: 'worker' });
    expect([await othersFinished(sql, A), await otherHolders(sql, A)]).toEqual([false, [B]]);
    await row(other, B, { copy: null, role: 'worker' });
    expect([await othersFinished(sql, A), await otherHolders(sql, A)]).toEqual([false, []]);
    /* ...and one disconnected, while the company's link has not taken the key it changes to then. */
    await row(other, B, { copy: 'ready', revoked: true });
    expect([await othersFinished(sql, A), await otherHolders(sql, A)]).toEqual([false, []]);
    await sql.query(`INSERT INTO public_links (company_id, name, url, key_enc, tunnel_enc, next_key_enc) VALUES ($1, 'acme', 'https://acme.example', 'k', 't', 'n')`, [company]);
    expect([await othersFinished(sql, A), await otherHolders(sql, A)]).toEqual([false, [B]]);
    await sql.query('UPDATE public_links SET next_key_enc = NULL');
    expect(await otherHolders(sql, A)).toEqual([]);
    /* One that may come to lead but has no network id cannot be asked: there is no list then. */
    const third = '0f0f0f0f-0000-4000-8000-0000000000c1';
    await row(other, B, { copy: 'ready' });
    await row(third, null, { copy: 'ready' });
    expect(await otherHolders(sql, A)).toEqual([]);
    await row(third, null, { copy: null, role: null });
    expect(await otherHolders(sql, A)).toEqual([B]);
    /* The machine the newest handover names as the leader before holds a database that led. */
    await row(other, B, { copy: null });
    await sql.query(`INSERT INTO net.handovers (id, from_machine_id, term_number, term_machine, applied, to_machine_id, at, kind) VALUES (gen_random_uuid(), $1, 7, $2, '0/1', $3, now(), 'takeover')`, [other, B, own]);
    expect(await othersFinished(sql, A)).toBe(true);
    /* Only the newest one counts. */
    const older = sql;
    await sql.query(`INSERT INTO net.handovers (id, from_machine_id, term_number, term_machine, applied, to_machine_id, at) VALUES (gen_random_uuid(), $1, 8, $2, '0/2', $3, now() + interval '1 minute')`, [own, A, other]);
    expect(await othersFinished(sql, A)).toBe(false);
    /* A database of the build before the network knows no copies and no handovers: there a lease takes no proof. */
    await row(other, B, { copy: 'ready' });
    expect(await othersFinished(older, A)).toBe(true);
    await older.query('ALTER TABLE net.handovers RENAME TO handovers_of_later');
    expect(await othersFinished(older, A)).toBe(false);
    await older.query('ALTER TABLE net.handovers_of_later RENAME TO handovers');
    await older.query('ALTER TABLE machines RENAME COLUMN copy_state TO copy_state_of_later');
    expect([await othersFinished(older, A), await otherHolders(older, A)]).toEqual([false, []]);
  });
});

async function slowLinkStand(opts: {
  probeMs: number | (() => number);
  linkEveryMs?: number;
  renew?: () => boolean | Promise<boolean>;
  probe?: (nonce: string) => Promise<{ machine: string; nonce: string } | null>;
  machine?: string;
  ownTerm?: () => Promise<Term | null>;
  taking?: KeeperOptions['taking'];
}) {
  const dir = mkdtempSync(join(tmpdir(), 'hh-proofs-keeper-'));
  const controlDir = mkdtempSync(join(tmpdir(), 'hh-proofs-ctrl-'));
  const app = http.createServer((_req, res) => res.writeHead(404).end());
  await new Promise<void>(resolve => app.listen(0, '127.0.0.1', resolve));
  const appPort = (app.address() as AddressInfo).port;
  if (!vi.isFakeTimers()) {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
    vi.setSystemTime(new Date('2026-11-14T01:14:00.000Z'));
  }
  const machine = opts.machine ?? A;
  const state = {
    needed: false, link: 'self' as 'self' | 'silent' | 'blackhole',
    /* The other machines that hold the data, and whether that can be read: slow is a read that runs out of its time,
       true one the database refuses. */
    others: [] as string[], unread: false as boolean | 'slow',
    /* Whether a copy finished can be read, in the same words. */
    neededUnread: false as boolean | 'slow',
    /* The database stands still: nothing asked of it is answered in its time. */
    still: false,
  };
  /* A statement given up after that long, as the keeper's own sessions give one up. */
  const unanswered = (ms: number): Promise<never> => new Promise((_resolve, reject) => void setTimeout(() => reject(new Error('Query read timeout')), ms));
  const lines: string[] = [];
  const lease = fakeLease({ renew: async allowedMs => (state.still ? unanswered(allowedMs!) : opts.renew ? await opts.renew() : true) });
  const take = lease.take;
  let termNumber = 0;
  lease.take = (kind, until, sync, term) => {
    if (state.still) return unanswered(2000);
    const picked = term ?? (opts.machine ? { number: ++termNumber, machine, split: kind === 'split' } : undefined);
    return take(kind, until, sync, picked);
  };
  const keeper = new Keeper({
    config: loadConfig({ HORNHOOF_SECRET: TEST_SECRET, HORNHOOF_CONTROL_DIR: controlDir, HORNHOOF_MACHINE_ID: machine, ACME_DIRECTORY: 'off' }),
    db: null,
    lease,
    app: { host: '127.0.0.1', port: appPort },
    frontHost: null,
    log: line => lines.push(line),
    host: '127.0.0.1',
    ports: { front: 0, linkHttp: 0, linkTls: 0 },
    dir,
    everyMs: 1000,
    linkEveryMs: opts.linkEveryMs ?? 3000,
    taking: opts.taking,
    reportEveryMs: 3_600_000,
    backupsEveryMs: 3_600_000,
    backupKeysRetryMs: 3_600_000,
    computer: { openEveryMs: 3_600_000, closedEveryMs: 3_600_000 },
    throughput: { start: () => undefined, stop: () => undefined, best: () => ({}) },
    proofs: {
      needed: async () => {
        if (state.still || state.neededUnread === 'slow') return unanswered(5000);
        if (state.neededUnread) throw new Error('the database does not answer');
        return state.needed;
      },
      others: async () => {
        if (state.still || state.unread === 'slow') return unanswered(5000);
        if (state.unread) throw new Error('the database does not answer');
        return state.others;
      },
      probe: opts.probe ?? (nonce =>
        new Promise(resolve => {
          if (state.link === 'blackhole') return;
          const waitMs = typeof opts.probeMs === 'function' ? opts.probeMs() : opts.probeMs;
          setTimeout(() => resolve(state.link === 'silent' ? null : { machine, nonce }), waitMs);
        })),
      ownTerm: opts.ownTerm ?? (async () => null),
      poll: async () => ({
        sent: { wall: Date.now(), mono: performance.now() },
        replied: performance.now(),
        route: { known: true, state: 'held', client: `acme-${machine.slice(0, 8)}-link`, generation: 1, since: 0, relayStarted: 100, evictionBound: 30, sync: { state: 'off', copy: null, epoch: 1, generation: 1, at: null } },
        health: { up: true, relayStarted: 100 },
      }),
      follow: async () => undefined,
    },
  });
  await keeper.start();
  onTestFinished(async () => {
    vi.useRealTimers();
    await keeper.stop();
    await new Promise<void>(resolve => app.close(() => resolve()));
    rmSync(dir, { recursive: true, force: true });
    rmSync(controlDir, { recursive: true, force: true });
  });
  return { keeper, lease, lines, state };
}

describe('keeping the lease when the first copy finishes on a slow link', () => {
  it('keeps leading without dropping to read when the first copy finishes near lease end and the link probe takes 1 s', async () => {
    let canRenew = true;
    const { keeper, lease, lines, state } = await slowLinkStand({ probeMs: 1000, linkEveryMs: 500, renew: () => canRenew });
    expect([keeper.mode(), keeper.term()?.number, keeper.linkWanted()]).toEqual(['lead', 1, true]);

    /* Renewals did not commit for 8 s while the machine still led alone, leaving 1.5 s on the standing lease. */
    canRenew = false;
    await vi.advanceTimersByTimeAsync(8000);
    expect([keeper.mode(), keeper.term()?.number]).toEqual(['lead', 1]);

    /* The first copy finishes while each link probe takes 1 s to answer. */
    canRenew = true;
    state.needed = true;
    for (let step = 0; step < 40; step++) {
      await vi.advanceTimersByTimeAsync(500);
      expect([step, keeper.mode(), keeper.term()?.number, keeper.linkWanted()]).toEqual([step, 'lead', 1, true]);
    }
    expect(lines.some(line => line.includes('Another machine holds a copy of the data'))).toBe(true);
    expect(lease.calls.filter(call => call.method === 'fence')).toEqual([]);
  });

  it('keeps leading without dropping to read when the first copy finishes while the link probe takes 3 s', async () => {
    const { keeper, lease, lines, state } = await slowLinkStand({ probeMs: 3000 });
    expect([keeper.mode(), keeper.term()?.number, keeper.linkWanted()]).toEqual(['lead', 1, true]);

    await vi.advanceTimersByTimeAsync(2500);
    state.needed = true;
    for (let step = 0; step < 50; step++) {
      await vi.advanceTimersByTimeAsync(500);
      expect([step, keeper.mode(), keeper.term()?.number, keeper.linkWanted()]).toEqual([step, 'lead', 1, true]);
    }
    expect(lines.some(line => line.includes('Another machine holds a copy of the data'))).toBe(true);
    expect(lease.calls.filter(call => call.method === 'fence')).toEqual([]);
  });

  it('logs missing proof naming the unanswered link and unnamed sync copy when renewals are skipped', async () => {
    const { keeper, lease, lines, state } = await slowLinkStand({ probeMs: 100 });
    expect(keeper.mode()).toBe('lead');

    state.link = 'silent';
    state.needed = true;
    await vi.advanceTimersByTimeAsync(5000);
    const missing = lines.filter(line => line.includes('missing proof'));
    expect(missing).toEqual(['Lease renewal skipped (missing proof: no answer from link probe; no sync copy named).']);
    expect(keeper.mode()).toBe('lead');

    await vi.advanceTimersByTimeAsync(9000);
    expect(keeper.mode()).toBe('read');
    expect(lease.calls.some(call => call.method === 'fence')).toBe(true);
  });

  it('keeps leading without false missing-proof lines when the first copy finishes near lease end and the link probe takes 3 s', async () => {
    let canRenew = true;
    const { keeper, lease, lines, state } = await slowLinkStand({ probeMs: 3000, linkEveryMs: 500, renew: () => canRenew });
    canRenew = false;
    await vi.advanceTimersByTimeAsync(8000);
    expect([keeper.mode(), keeper.term()?.number]).toEqual(['lead', 1]);

    canRenew = true;
    state.needed = true;
    for (let step = 0; step < 40; step++) {
      await vi.advanceTimersByTimeAsync(500);
      expect([step, keeper.mode(), keeper.term()?.number, keeper.linkWanted()]).toEqual([step, 'lead', 1, true]);
    }
    expect(lease.calls.filter(call => call.method === 'fence')).toEqual([]);
    expect(lines.filter(line => line.includes('missing proof'))).toEqual([]);
  });

  it('writes no missing-proof line over 30 s on a healthy 3 s +-300 ms link with 50 ms renewals, and writes one when the link goes silent', async () => {
    let n = 0;
    let fast = false;
    const { keeper, lease, lines, state } = await slowLinkStand({
      probeMs: () => (fast ? 200 : 3000 + ((n++ % 3) - 1) * 300),
      renew: () => new Promise(resolve => setTimeout(() => resolve(true), 50)),
    });
    await vi.advanceTimersByTimeAsync(2500);
    state.needed = true;

    for (let step = 0; step < 60; step++) {
      await vi.advanceTimersByTimeAsync(500);
      expect([step, keeper.mode(), keeper.term()?.number]).toEqual([step, 'lead', 1]);
    }
    expect(lease.calls.filter(call => call.method === 'fence')).toEqual([]);
    expect(lines.filter(line => line.includes('missing proof'))).toEqual([]);

    /* Real silence on the link surfaces the missing-proof warning before the lease fences. */
    state.link = 'blackhole';
    await vi.advanceTimersByTimeAsync(7000);
    expect(keeper.mode()).toBe('lead');
    expect(lines.filter(line => line.includes('missing proof'))).toEqual([
      'Lease renewal skipped (missing proof: link probe timed out; no sync copy named).',
    ]);

    /* Once a fresh probe recovers the standing lease, a later outage logs the same reason anew. */
    fast = true;
    state.link = 'self';
    await vi.advanceTimersByTimeAsync(2000);
    expect(keeper.mode()).toBe('lead');
    state.link = 'blackhole';
    await vi.advanceTimersByTimeAsync(7000);
    expect(keeper.mode()).toBe('lead');
    expect(lines.filter(line => line.includes('missing proof'))).toEqual([
      'Lease renewal skipped (missing proof: link probe timed out; no sync copy named).',
      'Lease renewal skipped (missing proof: link probe timed out; no sync copy named).',
    ]);
  });

  it('writes no missing-proof line over 30 s on a healthy 4.5 s link with 50 ms renewals', async () => {
    const { keeper, lease, lines, state } = await slowLinkStand({
      probeMs: 4500,
      renew: () => new Promise(resolve => setTimeout(() => resolve(true), 50)),
    });
    await vi.advanceTimersByTimeAsync(2500);
    state.needed = true;
    for (let step = 0; step < 60; step++) {
      await vi.advanceTimersByTimeAsync(500);
      expect([step, keeper.mode(), keeper.term()?.number]).toEqual([step, 'lead', 1]);
    }
    expect(lease.calls.filter(call => call.method === 'fence')).toEqual([]);
    expect(lines.filter(line => line.includes('missing proof'))).toEqual([]);
  });
});

const D = 'd0'.repeat(16);
type Says = (machine: string, term: Term) => Beat['stance'] | null;
const followsIt: Says = (_machine, term) => ({ kind: 'follow', term });

/* The keeper above, leading, with one other machine that holds the data and answers each beat with what the test says.
   Then the relay falls silent, with no copy named for its commits, while that machine's copy is not whole. */
async function silentRelay(others: string[] = [B], opts: Parameters<typeof slowLinkStand>[0] = { probeMs: 100 }) {
  const stand = await slowLinkStand(opts);
  const { keeper, state } = stand;
  const said = { says: followsIt as Says };
  const beats = keeper.beats()['opts'];
  beats.peers = () => others.map(networkId => ({ machine: networkId, networkId }));
  beats.ask = async networkId => {
    const stance = said.says(networkId, keeper.term() ?? TERM);
    return stance && { status: 200, body: { machine: networkId, host: 'copy', stance, number: 2, reach: null, ready: false, full: false } };
  };
  keeper.beats().start();
  await vi.advanceTimersByTimeAsync(2000);
  state.others = others;
  state.link = 'blackhole';
  state.needed = true;
  const fences = () => stand.lease.calls.filter(call => call.method === 'fence').length;
  return { ...stand, said, fences };
}

describe('keeping the lease while the relay is silent', () => {
  it('leads on while every other machine that holds the data answers that it follows its term', async () => {
    const { keeper, said, fences, lines } = await silentRelay([B, D]);
    for (let step = 0; step < 60; step++) {
      await vi.advanceTimersByTimeAsync(1000);
      expect([step, keeper.mode(), keeper.term()?.number]).toEqual([step, 'lead', 1]);
    }
    expect([fences(), lines.filter(line => line.includes('missing proof'))]).toEqual([0, []]);
    /* The answers stop: the lease ends within a lease of the last one. */
    said.says = () => null;
    await vi.advanceTimersByTimeAsync(LEASE_MS + 1000);
    expect([keeper.mode(), fences()]).toEqual(['read', 1]);
  });

  const cannotVouch: [string, Says, string[]][] = [
    ['says nothing', () => null, [B]],
    ['is taking the server', () => ({ kind: 'attempting' }), [B]],
    ['follows another term', (_machine, term) => ({ kind: 'follow', term: { ...term, number: term.number + 5 } }), [B]],
    ['holds no lease and would lead', (_machine, term) => ({ kind: 'idle', term }), [B]],
    ['is one of two, and the other follows', (machine, term) => (machine === B ? { kind: 'follow', term } : null), [B, D]],
  ];
  it.each(cannotVouch)('ends its lease as before while another machine %s', async (_what, says, others) => {
    const { keeper, said, fences } = await silentRelay(others);
    said.says = says;
    await vi.advanceTimersByTimeAsync(2 * LEASE_MS);
    expect([keeper.mode(), fences()]).toEqual(['read', 1]);
  });

  it('ends its lease once one machine\'s answer is older than a lease, though the other answers each second', async () => {
    const { keeper, said, fences } = await silentRelay([B, D]);
    await vi.advanceTimersByTimeAsync(LEASE_MS);
    said.says = (machine, term) => (machine === B ? { kind: 'follow', term } : null);
    await vi.advanceTimersByTimeAsync(LEASE_MS / 2);
    expect([keeper.mode(), fences()]).toEqual(['lead', 0]);
    await vi.advanceTimersByTimeAsync(LEASE_MS / 2 + 1000);
    expect([keeper.mode(), fences()]).toEqual(['read', 1]);
  });

  it('ends its lease at once when another machine says it leads under a higher term', async () => {
    const { keeper, said, lines } = await silentRelay();
    await vi.advanceTimersByTimeAsync(LEASE_MS);
    expect(keeper.mode()).toBe('lead');
    said.says = (machine, term) => ({ kind: 'lead', term: { number: term.number + 1, machine, split: false }, lease: 'normal', sync: null, until: 0 });
    await vi.advanceTimersByTimeAsync(2000);
    expect(keeper.mode()).toBe('read');
    expect(lines.some(line => line.startsWith('The lease ended (copy leads under term 2)'))).toBe(true);
  });

  it('ends its lease when which machines hold the data cannot be read', async () => {
    const { keeper, state, fences } = await silentRelay();
    await vi.advanceTimersByTimeAsync(LEASE_MS);
    expect(keeper.mode()).toBe('lead');
    state.unread = true;
    await vi.advanceTimersByTimeAsync(2 * LEASE_MS);
    expect([keeper.mode(), fences()]).toEqual(['read', 1]);
  });
});

describe('#2196 diagnostic on v0.46.0', () => {
  const cases = ['empty', 'timeout', 'late'] as const;
  type ProbeCase = (typeof cases)[number] | 'timely';

  function probeFor(kind: ProbeCase) {
    const replies: { sent: number; at: number }[] = [];
    const probe = (nonce: string): Promise<{ machine: string; nonce: string } | null> => new Promise(resolve => {
      if (kind === 'timeout') return;
      const sent = performance.now();
      setTimeout(() => {
        replies.push({ sent, at: performance.now() });
        resolve(kind === 'empty' ? null : { machine: A, nonce });
      }, kind === 'late' ? 15_000 : 100);
    });
    return { probe, replies };
  }

  function until(keeper: Keeper): number {
    const stance = keeper.beats().own().stance;
    expect(stance.kind).toBe('lead');
    if (stance.kind !== 'lead') throw new Error('Expected a standing lease');
    expect(stance.sync).toBeNull();
    return stance.until;
  }

  it.each(cases)('renews from both holders during a %s probe', async kind => {
    const link = probeFor(kind);
    const { keeper, lines, fences } = await silentRelay([B, C], { probeMs: 100, probe: link.probe, machine: A });
    await vi.advanceTimersByTimeAsync(4000);
    const firstUntil = until(keeper);
    for (let step = 0; step < 24; step++) {
      await vi.advanceTimersByTimeAsync(1000);
      expect([keeper.mode(), keeper.term(), keeper.linkWanted()]).toEqual(['lead', { number: 1, machine: A, split: false }, true]);
    }
    const proofs = keeper['leaseProofs']!;
    const oldest = [B, C].map(machine => keeper.beats().answer(machine)!.sent!).sort((a, b) => a.mono - b.mono)[0]!;
    expect(proofs.proof()).toEqual(oldest);
    expect(proofs['byLink']).toBeNull();
    expect(until(keeper)).toBeGreaterThan(firstUntil);
    expect(fences()).toBe(0);
    expect(lines.filter(line => line.startsWith('Lease renewal skipped'))).toEqual([]);
    if (kind === 'late') expect(link.replies[0]!.at - link.replies[0]!.sent).toBe(15_000);
    console.info('holders', { probe: kind, term: 1, proofMs: oldest.mono, leaseGainedMs: until(keeper) - firstUntil, fences: fences() });
  });

  it('renews from a timely link despite a missing holder', async () => {
    const { probe } = probeFor('timely');
    const { keeper, said, fences } = await silentRelay([B, C], { probeMs: 100, probe, machine: A });
    said.says = (machine, term) => machine === B ? { kind: 'follow', term } : null;
    await vi.advanceTimersByTimeAsync(4000);
    const firstUntil = until(keeper);
    for (let step = 0; step < 24; step++) {
      await vi.advanceTimersByTimeAsync(1000);
      expect([keeper.mode(), keeper.term()?.number, keeper.linkWanted()]).toEqual(['lead', 1, true]);
    }
    const proofs = keeper['leaseProofs']!;
    expect(proofs.allFollow(keeper.term()!, [B, C])).toBe(false);
    expect(proofs['byLink']).not.toBeNull();
    expect(proofs.proof()).toEqual(proofs['byLink']);
    expect(until(keeper)).toBeGreaterThan(firstUntil);
    expect(fences()).toBe(0);
    console.info('link', { term: 1, proofMs: proofs.proof()?.mono, leaseGainedMs: until(keeper) - firstUntil, fences: fences() });
  });

  it.each(['missing', 'stale', 'wrong term'] as const)('fences at expiry when one holder is %s and the link cannot prove the term', async holder => {
    const link = probeFor(holder === 'missing' ? 'empty' : holder === 'stale' ? 'timeout' : 'late');
    const { keeper, said, fences, lines } = await silentRelay([B, C], { probeMs: 100, probe: link.probe, machine: A });
    if (holder === 'stale') await vi.advanceTimersByTimeAsync(12_000);
    said.says = (machine, term) => {
      if (machine === B) return { kind: 'follow', term };
      return holder === 'wrong term' ? { kind: 'follow', term: { ...term, number: term.number + 1 } } : null;
    };
    await vi.advanceTimersByTimeAsync(3000);
    const expires = until(keeper);
    const last = expires - LEASE_MS;
    await vi.advanceTimersByTimeAsync(expires - Date.now() - 1);
    expect([keeper.mode(), keeper.term()?.number, fences()]).toEqual(['lead', 1, 0]);
    await vi.advanceTimersByTimeAsync(1);
    expect([keeper.mode(), keeper.term(), keeper.linkWanted(), fences()]).toEqual(['read', null, false, 1]);
    await vi.advanceTimersByTimeAsync(15_000);
    expect([keeper.mode(), keeper.term(), fences()]).toEqual(['read', null, 1]);
    if (holder === 'wrong term') expect(link.replies.some(reply => reply.at > expires - (Date.now() - performance.now()))).toBe(true);
    const reason = lines.find(line => line.startsWith('Lease renewal skipped'));
    expect(reason).toContain(holder === 'missing' ? 'no answer from link probe' : 'link probe timed out');
    expect(reason).toContain('no sync copy named');
    console.info('expiry', { holder, term: 1, lastProof: new Date(last).toISOString(), expires: new Date(expires).toISOString(), mode: keeper.mode(), reason });
  });

  it('keeps A in read after the second keeper takes T+1 and a late T reply arrives', async () => {
    const link = probeFor('late');
    const a = await silentRelay([B, C], { probeMs: 100, probe: link.probe, machine: A });
    const previous = a.keeper.term()!;
    let mayPromote = false;
    let allowPromotion!: () => void;
    const b = await slowLinkStand({
      probeMs: 100, machine: B, ownTerm: async () => previous,
      taking: ({ tunnel }) => {
        allowPromotion = () => {
          tunnel.start();
          mayPromote = true;
        };
        return {
          start: async () => undefined, stop: async () => undefined,
          leads: () => mayPromote,
          handle: async () => ({ status: 404, body: {} }),
        };
      },
    });
    b.state.needed = true;
    b.state.others = [A, C];
    const beats = a.keeper.beats()['opts'];
    const ask = beats.ask;
    beats.ask = async (machine, ...args) => {
      if (machine !== B) return ask(machine, ...args);
      if (!mayPromote) return null;
      return { status: 200, body: b.keeper.beats().own() };
    };
    const transitions: { ms: number; a: string; b: string }[] = [];
    const sample = () => {
      const left = a.keeper.mode();
      const right = b.keeper.mode();
      expect(left === 'lead' && right === 'lead').toBe(false);
      if (transitions.at(-1)?.a !== left || transitions.at(-1)?.b !== right) {
        transitions.push({ ms: performance.now(), a: left, b: right });
      }
    };
    await vi.advanceTimersByTimeAsync(3000);
    const expires = until(a.keeper);
    const lastProof = expires - LEASE_MS;
    const eligibleAt = expires + 1000;
    expect([a.keeper.term(), b.keeper.term(), b.lease.calls.filter(call => call.method === 'take')]).toEqual([previous, null, []]);
    sample();
    while (Date.now() < eligibleAt) {
      await vi.advanceTimersByTimeAsync(100);
      sample();
    }
    expect([a.keeper.mode(), a.keeper.linkWanted(), a.fences()]).toEqual(['read', false, 1]);
    expect(link.replies).toHaveLength(0);
    const take = b.lease.take;
    b.lease.take = (...args) => {
      expect([a.keeper.mode(), a.fences()]).toEqual(['read', 1]);
      return take(...args);
    };
    allowPromotion();
    for (let step = 0; step < 160; step++) {
      await vi.advanceTimersByTimeAsync(100);
      sample();
    }
    const next = { ...previous, number: previous.number + 1, machine: B };
    expect(b.keeper.term()).toEqual(next);
    expect(a.keeper.beats().answer(B)?.beat.stance).toMatchObject({ kind: 'lead', term: next });
    expect([a.keeper.mode(), a.keeper.term(), a.keeper.linkWanted(), a.fences()]).toEqual(['read', null, false, 1]);
    expect([b.keeper.mode(), b.keeper.linkWanted(), b.lease.calls.filter(call => call.method === 'take').length]).toEqual(['lead', true, 1]);
    expect(a.lease.calls.filter(call => call.method === 'take')).toHaveLength(1);
    expect(link.replies[0]!.at).toBeGreaterThan(transitions.at(-1)!.ms);
    console.info('promotion', {
      from: previous.number,
      to: next.number,
      lastProof: new Date(lastProof).toISOString(),
      transitions,
      firstLateReplyMs: link.replies[0]!.at,
      aTerm: a.keeper.term(),
      aFences: a.fences(),
      bLinkWanted: b.keeper.linkWanted(),
    });
  });
});

describe('keeping the lease while the database stands still', () => {
  const kept = (lines: string[]) => lines.filter(line => line.startsWith('The lease is kept'));
  const leading = (keeper: Keeper) => [keeper.mode(), keeper.term()?.number, keeper.linkWanted()];

  it('leads on, with its link, while no other machine could lead, and renews the same term once the database answers', async () => {
    const { keeper, lease, lines, state } = await slowLinkStand({ probeMs: 100 });
    state.still = true;
    for (let step = 0; step < 60; step++) {
      await vi.advanceTimersByTimeAsync(1000);
      expect([step, ...leading(keeper)]).toEqual([step, 'lead', 1, true]);
      /* It tells the others it leads, as it does. */
      expect(keeper.beats().own().stance).toMatchObject({ kind: 'lead', term: { number: 1 } });
    }
    expect(lease.calls.filter(call => call.method === 'fence')).toEqual([]);
    expect(kept(lines)).toEqual([expect.stringContaining('Query read timeout), and no other machine could lead.')]);

    state.still = false;
    await vi.advanceTimersByTimeAsync(2 * LEASE_MS);
    expect(leading(keeper)).toEqual(['lead', 1, true]);
    expect((keeper.beats().own().stance as { until: number }).until).toBeGreaterThan(Date.now() + LEASE_MS / 2);
    expect(lease.calls.filter(call => call.method === 'take')).toHaveLength(1);
  });

  it('keeps it as the only machine that could lead only by a word asked for within a minute of its last renewal', async () => {
    const { keeper, lease, state } = await slowLinkStand({ probeMs: 100 });
    const fences = () => lease.calls.filter(call => call.method === 'fence').length;
    await vi.advanceTimersByTimeAsync(5000);
    /* Whether a copy finished cannot be read in its time for a while, though renewals commit: the word read before that
       none did still says no other machine could lead. */
    state.neededUnread = 'slow';
    await vi.advanceTimersByTimeAsync(40_000);
    state.still = true;
    await vi.advanceTimersByTimeAsync(3 * LEASE_MS);
    expect([...leading(keeper), fences()]).toEqual(['lead', 1, true, 0]);
    /* Read once more, and then not for longer than a minute: a copy may have finished since (#2335). */
    state.still = false;
    state.neededUnread = false;
    await vi.advanceTimersByTimeAsync(2 * LEASE_MS);
    state.neededUnread = 'slow';
    await vi.advanceTimersByTimeAsync(70_000);
    expect([keeper.mode(), fences()]).toEqual(['lead', 0]);
    state.still = true;
    await vi.advanceTimersByTimeAsync(LEASE_MS + LEASE_MS / 2 + 1000);
    expect([keeper.mode(), keeper.term(), fences()]).toEqual(['read', null, 1]);
  });

  it('keeps it as the only machine that could lead by no word read before one the database refused, though renewals commit since', async () => {
    const { keeper, lease, state } = await slowLinkStand({ probeMs: 100 });
    const fences = () => lease.calls.filter(call => call.method === 'fence').length;
    await vi.advanceTimersByTimeAsync(5000);
    /* The database answers, but not whether a copy finished: that is no slow database, and one may finish meanwhile. */
    state.neededUnread = true;
    await vi.advanceTimersByTimeAsync(20_000);
    expect([keeper.mode(), fences()]).toEqual(['lead', 0]);
    state.still = true;
    await vi.advanceTimersByTimeAsync(LEASE_MS + LEASE_MS / 2 + 1000);
    expect([keeper.mode(), keeper.term(), fences()]).toEqual(['read', null, 1]);
  });

  it('ends a lease it keeps at once when another machine says it leads under a higher term, though none was known to be able to', async () => {
    const { keeper, lease, state } = await slowLinkStand({ probeMs: 100 });
    const said = { says: followsIt as Says };
    const beats = keeper.beats()['opts'];
    beats.peers = () => [{ machine: B, networkId: B }];
    beats.ask = async networkId => ({ status: 200, body: { machine: networkId, host: 'copy', stance: said.says(networkId, keeper.term() ?? TERM), number: 2, reach: null, ready: false, full: false } });
    keeper.beats().start();
    state.still = true;
    await vi.advanceTimersByTimeAsync(3 * LEASE_MS);
    expect(keeper.mode()).toBe('lead');
    said.says = (machine, term) => ({ kind: 'lead', term: { number: term.number + 1, machine, split: false }, lease: 'normal', sync: null, until: 0 });
    /* It stands no more from the beat that says so; the fence comes once the renewal on its way is given up. */
    await vi.advanceTimersByTimeAsync(2000);
    expect([keeper.mode(), keeper.term()]).toEqual(['read', null]);
    await vi.advanceTimersByTimeAsync(LEASE_MS / 2);
    expect(lease.calls.filter(call => call.method === 'fence')).toHaveLength(1);
  });

  /* The relay silent too, so nothing but the others' word could keep the lease. */
  async function stillWithOthers(link: 'self' | 'blackhole') {
    const stand = await silentRelay([B, D]);
    stand.state.link = link;
    await vi.advanceTimersByTimeAsync(5000);
    stand.state.still = true;
    for (let step = 0; step < 60; step++) {
      await vi.advanceTimersByTimeAsync(1000);
      expect([step, ...leading(stand.keeper)]).toEqual([step, 'lead', 1, true]);
    }
    expect([stand.fences(), kept(stand.lines)]).toEqual([0, [expect.stringContaining('and every machine that may lead follows this term.')]]);
    return stand;
  }

  it.each(['self', 'blackhole'] as const)('leads on while every machine that holds the data follows its term (the link probe: %s), and renews the same term once the database answers', async link => {
    const { keeper, lease, state, fences } = await stillWithOthers(link);
    state.still = false;
    await vi.advanceTimersByTimeAsync(2 * LEASE_MS);
    expect([...leading(keeper), fences()]).toEqual(['lead', 1, true, 0]);
    expect((keeper.beats().own().stance as { until: number }).until).toBeGreaterThan(Date.now() + LEASE_MS / 2);
    expect(lease.calls.filter(call => call.method === 'take')).toHaveLength(1);
  });

  it('keeps it only by a list of the machines that hold the data asked for within a minute of its last renewal', async () => {
    const { keeper, state, fences } = await silentRelay([B, D]);
    state.link = 'self';
    await vi.advanceTimersByTimeAsync(5000);
    /* The list cannot be read in its time for a while, though renewals commit: the one read before still says who may lead. */
    state.unread = 'slow';
    await vi.advanceTimersByTimeAsync(40_000);
    state.still = true;
    await vi.advanceTimersByTimeAsync(3 * LEASE_MS);
    expect([...leading(keeper), fences()]).toEqual(['lead', 1, true, 0]);
    /* Read once more, and then not for longer than a minute: a machine may have joined that the list does not name. */
    state.still = false;
    state.unread = false;
    await vi.advanceTimersByTimeAsync(2 * LEASE_MS);
    state.unread = 'slow';
    await vi.advanceTimersByTimeAsync(70_000);
    expect([keeper.mode(), fences()]).toEqual(['lead', 0]);
    state.still = true;
    await vi.advanceTimersByTimeAsync(LEASE_MS + LEASE_MS / 2 + 1000);
    expect([keeper.mode(), fences()]).toEqual(['read', 1]);
  });

  it('keeps it by no list read before one the database refused, though renewals commit since', async () => {
    const { keeper, state, fences } = await silentRelay([B, D]);
    state.link = 'self';
    await vi.advanceTimersByTimeAsync(5000);
    /* The database answers, but not with the list: that is no slow database, and a machine may join that no list names. */
    state.unread = true;
    await vi.advanceTimersByTimeAsync(20_000);
    expect([keeper.mode(), fences()]).toEqual(['lead', 0]);
    state.still = true;
    await vi.advanceTimersByTimeAsync(LEASE_MS + LEASE_MS / 2 + 1000);
    expect([keeper.mode(), keeper.term(), fences()]).toEqual(['read', null, 1]);
  });

  it('ends a lease it keeps once the database answers again, though not with the list, so nothing renews it', async () => {
    const { keeper, state, fences } = await stillWithOthers('blackhole');
    /* No proof but the others' word, and no list to ask them by: the lease ends as it would have, and is not kept on. */
    state.still = false;
    state.unread = true;
    await vi.advanceTimersByTimeAsync(2 * LEASE_MS);
    expect([keeper.mode(), keeper.term(), fences()]).toEqual(['read', null, 1]);
  });

  const mayLead: [string, Says][] = [
    ['says nothing', machine => (machine === B ? { kind: 'follow', term: null } : null)],
    ['is taking the server', () => ({ kind: 'attempting' })],
    ['follows another term', (_machine, term) => ({ kind: 'follow', term: { ...term, number: term.number + 5 } })],
    ['holds no lease and would lead', (_machine, term) => ({ kind: 'idle', term })],
    ['is one of two, and the other follows', (machine, term) => (machine === B ? { kind: 'follow', term } : null)],
  ];
  it.each(mayLead)('ends the lease it keeps, as it would have, once another machine %s', async (_what, says) => {
    const { keeper, said, fences } = await stillWithOthers('self');
    said.says = says;
    /* Within a lease of the last word that vouched, and the time of a renewal on its way. */
    await vi.advanceTimersByTimeAsync(LEASE_MS + LEASE_MS / 2 + 1000);
    expect([keeper.mode(), keeper.term(), fences()]).toEqual(['read', null, 1]);
  });
});
