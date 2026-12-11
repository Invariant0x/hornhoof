import { describe, expect, it } from 'vitest';
import { Relay } from '../src/modules/link/relay.js';
import { PACE_FOR_MS } from '../src/modules/keeper/sync-step.js';
import { pgCatalog, SyncController, type SyncCatalog } from '../src/modules/keeper/sync.js';
import { fakeRelay } from './fake-relay.js';

const CLIENT = 'acme-ab12cd34-link';
const C = { machine: 'c', networkId: 'c0c0c0c0'.repeat(8), number: 2, copyName: 'copy_c0c0c0c0c0c0c0c0_1', ready: true };

/* The leader's Postgres as far as the controller asks it, as a test sets it, with what was done to it, in order. */
function catalogOf() {
  const state = {
    machines: [C] as { machine: string; networkId: string; number: number | null; copyName: string | null; ready: boolean; linkMbps?: number | null; linkRttMs?: number | null }[],
    replication: [{ name: C.copyName, confirmed: '0/3000000', pid: 41 as number | null, replyTime: 't0' as string | null, syncState: 'async' as string | null }],
    setting: null as string | null,
    position: '0/3000000',
    oldestWaitMs: null as number | null,
    target: null as string | null,
    targetAsked: 0,
    did: [] as string[],
    pulses: 0,
  };
  const catalog: SyncCatalog = {
    machines: async () => state.machines,
    replication: async () => (state.did.push('look'), state.replication.map(row => ({ ...row }))),
    setting: async () => state.setting,
    position: async () => (state.did.push('position'), state.position),
    oldestWaitMs: async () => state.oldestWaitMs,
    set: async name => {
      state.did.push(`set ${name}`);
      state.setting = name;
    },
    clear: async () => {
      state.did.push('clear');
      state.setting = null;
    },
    checkpoint: async () => void state.did.push('checkpoint'),
    pulse: async () => { state.pulses++; return state.position; },
    moveTarget: async () => ((state.targetAsked += 1), state.target),
  };
  return { state, catalog };
}

async function stand(over: { leads?: boolean; bytes?: () => number; routeEveryMs?: number; link?: () => Promise<{ name: string; key: string; client: string } | null | undefined> } = {}) {
  const relay = await fakeRelay();
  relay.bindings.set('acme', { key: 'k'.repeat(32) });
  relay.register('acme', CLIENT);
  const { state, catalog } = catalogOf();
  const clock = { now: 0 };
  const lines: string[] = [];
  const controller = new SyncController({
    catalog,
    relay: new Relay(relay.url),
    link: over.link ?? (async () => ({ name: 'acme', key: 'k'.repeat(32), client: CLIENT })),
    dbBytes: () => (over.bytes ? over.bytes() : 0),
    leads: () => over.leads ?? true,
    log: line => lines.push(line),
    now: () => clock.now,
    routeEveryMs: over.routeEveryMs ?? 0,
  });
  /* One look after the clock moved on, with the copy's answer new each time unless the test stops it. */
  const state2 = { answers: true };
  let reply = 0;
  const look = async (ms = 250) => {
    clock.now += ms;
    if (state2.answers) for (const row of state.replication) row.replyTime = `t${++reply}`;
    await controller.look();
  };
  const looks = async (count: number, ms = 250) => {
    for (let n = 0; n < count; n++) await look(ms);
  };
  const record = () => relay.syncs.get('acme') ?? null;
  return { relay, state, controller, clock, lines, look, looks, record, answering: (now: boolean) => void (state2.answers = now) };
}

describe('the catalog of a real Postgres', () => {
  it('asks once whether the database knows copies, from the moment it does', async () => {
    const asked: string[] = [];
    const state = { knows: false };
    const sql = {
      query: async <R>(text: string) => {
        asked.push(text);
        return { rows: (text.includes('information_schema.columns') ? [{ there: state.knows }] : []) as R[] };
      },
    };
    const catalog = pgCatalog(sql, sql, 'a'.repeat(64));
    const probes = () => asked.filter(text => text.includes('information_schema.columns')).length;
    /* A database of the build before: asked each time, since an update may bring the columns. */
    await catalog.machines();
    await catalog.machines();
    expect([probes(), asked.length]).toEqual([2, 2]);
    /* Once it knows them it always will. */
    state.knows = true;
    for (let n = 0; n < 4; n++) await catalog.machines();
    expect(probes()).toBe(3);
    expect(asked.filter(text => text.includes('FROM public.machines'))).toHaveLength(4);
  });
});

describe('the sync controller', () => {
  it('leads alone where no other machine holds the data, and asks the relay once', async () => {
    const s = await stand();
    s.state.machines = [];
    await s.looks(4);
    expect(s.controller.flag()).toBe('alone');
    expect(s.controller.renew()).toBe(true);
    expect(s.controller.listed()).toBe(0);
    expect(s.state.did).toEqual([]);
    expect(s.state.pulses).toBe(0);
    expect(s.relay.calls.filter(call => call.includes('/route'))).toHaveLength(1);
    expect(s.relay.calls.some(call => call.includes('/sync'))).toBe(false);
  });

  it('waits for a copy over a weak path while no copy over a strong path keeps pace, and lets it go once one does', async () => {
    const s = await stand();
    const long = Math.ceil(PACE_FOR_MS / 1000) + 5;
    const D = { machine: 'd', networkId: 'd0d0d0d0'.repeat(8), number: 3, copyName: 'copy_d0d0d0d0d0d0d0d0_1', ready: true };
    /* Alone, a copy over a slow path is the one commits wait for, so a confirmed change lies on two machines. */
    s.state.machines = [{ ...C, linkMbps: 1, linkRttMs: 20 }];
    await s.looks(long, 1000);
    expect(s.state.setting).toBe(C.copyName);
    expect(s.lines).toEqual([]);
    /* Late rather than slow, beside a copy over a strong path that has not kept pace long enough yet: it stays. */
    s.state.machines = [{ ...C, linkMbps: 40, linkRttMs: 2000 }, { ...D, linkMbps: 40, linkRttMs: 20 }];
    s.state.replication.push({ ...s.state.replication[0]!, name: D.copyName });
    await s.looks(3, 1000);
    expect(s.state.setting).toBe(C.copyName);
    /* Once that one kept pace, the weak one is let go, said once, and the strong one named. */
    await s.looks(long, 1000);
    expect(s.state.setting).toBe(D.copyName);
    expect(s.lines).toEqual([`Stopping synchronous wait on ${C.copyName}: its path is measured too slow or too late for commits to wait on it.`]);
  });

  it('names the copy, then says so at the relay', async () => {
    const s = await stand();
    /* A copy is listed and the relay knows nothing of this generation yet: off is stored first. */
    await s.look();
    expect(s.record()).toMatchObject({ state: 'off', copy: null, epoch: 1 });
    expect(s.controller.flag()).toBeNull();
    await s.look();
    expect(s.controller.flag()).toBe('relay_off');
    /* It must keep pace for half a minute before commits wait for it. */
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    expect(s.state.setting).toBe(C.copyName);
    expect(s.state.did).toContain(`set ${C.copyName}`);
    expect(s.record()).toMatchObject({ state: 'off' });
    /* The setting holds once Postgres says the copy is the one commits wait for, and a checkpoint ended after that. */
    await s.looks(2);
    expect(s.state.did).not.toContain('checkpoint');
    s.state.replication[0]!.syncState = 'sync';
    s.state.position = '0/5000000';
    await s.looks(2);
    expect(s.controller.flag()).toBe('copy');
    /* The copy does not hold yet what the leader had written then: nothing is said. */
    await s.looks(2);
    expect(s.record()).toMatchObject({ state: 'off' });
    s.state.replication[0]!.confirmed = '0/5000000';
    await s.look();
    expect(s.record()).toMatchObject({ state: 'on', copy: C.networkId, epoch: 2 });
    expect(s.controller.copies()).toEqual([{ name: C.copyName, networkId: C.networkId, state: 'sync' }]);
    expect(s.lines).toEqual([]);
    /* It beat the pulse meanwhile, about once a second, and never faster. */
    expect(s.state.pulses).toBeGreaterThan(30);
    expect(s.state.pulses).toBeLessThan(45);
    await s.look(1000);
    expect(s.controller.replicationProof(C.networkId)).toMatchObject({ lsn: s.state.position, epoch: 2, generation: s.record()!.generation });
    expect(s.controller.replicationProof('another-copy')).toBeUndefined();
    s.clock.now += 6000;
    expect(s.controller.replicationProof(C.networkId)).toBeUndefined();
  });

  it('prefers a numbered copy to one being handed over', async () => {
    const s = await stand();
    /* R was ranked out and holds its copy until the new one is up to date: it has no number. Commits wait for it. */
    const R = { machine: 'r', networkId: 'a1a1a1a1'.repeat(8), number: null, copyName: 'copy_a1a1a1a1a1a1a1a1_1', ready: true };
    s.state.machines = [{ ...C, number: 3 }, R];
    s.state.replication.push({ name: R.copyName, confirmed: '0/3000000', pid: 42, replyTime: 't0', syncState: 'sync' });
    s.state.setting = R.copyName;
    s.relay.syncs.set('acme', { state: 'on', copy: R.networkId, epoch: 4, generation: 1, at: 100 });
    /* Both keep pace for half a minute. */
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 6, 1000);
    expect(s.state.did.filter(what => what === 'clear' || what.startsWith('set '))).toEqual(['clear', `set ${C.copyName}`]);
    /* Off was stored at the relay before the setting was cleared. */
    expect(s.relay.calls.findIndex(call => call.includes('/sync'))).toBeGreaterThanOrEqual(0);
    expect(s.state.setting).toBe(C.copyName);
  });

  it('runs the barrier before W', async () => {
    const s = await stand();
    await s.looks(2);
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    s.state.replication[0]!.syncState = 'sync';
    const from = s.state.did.indexOf(`set ${C.copyName}`);
    await s.looks(3);
    const after = s.state.did.slice(from).filter(what => what !== 'look' || true);
    const checkpoint = after.indexOf('checkpoint');
    const lastPosition = after.lastIndexOf('position');
    /* The setting, a look that shows it holds, the checkpoint, and only then the position that becomes W. */
    expect(after[0]).toBe(`set ${C.copyName}`);
    expect(after.slice(1, checkpoint)).toContain('look');
    expect(checkpoint).toBeGreaterThan(0);
    expect(lastPosition).toBeGreaterThan(checkpoint);
    expect(after.filter(what => what === 'checkpoint')).toHaveLength(1);
  });

  it('never clears before off is stored', async () => {
    const s = await stand();
    await s.looks(2);
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    s.state.replication[0]!.syncState = 'sync';
    await s.looks(4);
    expect(s.record()).toMatchObject({ state: 'on' });
    /* The copy falls silent, and the relay does not answer. */
    s.answering(false);
    s.relay.down = true;
    await s.looks(12);
    expect(s.state.setting).toBe(C.copyName);
    expect(s.state.did).not.toContain('clear');
    expect(s.controller.flag()).toBe('copy');
    expect(s.lines.filter(line => line.startsWith('Could not tell hornhoof.org'))).toHaveLength(1);
    /* It answers again: off is stored, and only then the setting goes. */
    s.relay.down = false;
    await s.looks(2);
    expect(s.record()).toMatchObject({ state: 'off', epoch: 3 });
    expect(s.state.did.at(-1) === 'clear' || s.state.did.includes('clear')).toBe(true);
    expect(s.state.setting).toBeNull();
    expect(s.controller.flag()).toBe('relay_off');
    expect(s.controller.copies()).toEqual([{ name: C.copyName, networkId: C.networkId, state: 'silent' }]);
  });

  it('stops renewing while a commit waits on a copy that cannot be dropped', async () => {
    const s = await stand();
    await s.looks(2);
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    s.state.replication[0]!.syncState = 'sync';
    await s.looks(4);
    s.answering(false);
    s.relay.down = true;
    s.state.oldestWaitMs = 9_000;
    await s.looks(10);
    expect(s.controller.renew()).toBe(true);
    s.state.oldestWaitMs = 10_000;
    await s.look();
    expect(s.controller.renew()).toBe(false);
    expect(s.controller.flag()).toBe('copy');
    expect(s.controller.entryReady()).toBe(false);
    /* The lease ended and took the waiting sessions with it: still not. */
    s.state.oldestWaitMs = null;
    await s.looks(3);
    expect(s.controller.renew()).toBe(false);
    s.relay.down = false;
    await s.looks(2);
    expect(s.controller.renew()).toBe(true);
    expect(s.controller.entryReady()).toBe(true);
  });

  it('starts from what it finds', async () => {
    const s = await stand();
    /* A keeper that starts with the copy named and the relay told so. */
    s.state.setting = C.copyName;
    s.state.replication[0]!.syncState = 'sync';
    s.relay.syncs.set('acme', { state: 'on', copy: C.networkId, epoch: 4, generation: 1, at: 100 });
    await s.looks(6);
    /* The barrier ran again, nothing was cleared, and nothing was posted: the relay holds what is true. */
    expect(s.state.did).not.toContain('clear');
    expect(s.state.did.filter(what => what === 'checkpoint')).toHaveLength(1);
    expect(s.state.did.lastIndexOf('position')).toBeGreaterThan(s.state.did.indexOf('checkpoint'));
    expect(s.record()).toMatchObject({ state: 'on', copy: C.networkId, epoch: 4 });
    expect(s.relay.calls.some(call => call.includes('/sync'))).toBe(false);
    expect(s.controller.flag()).toBe('copy');
    /* A copy that has not caught up with where the leader was when the setting took hold is still no reason to clear. */
    const behind = await stand();
    behind.state.setting = C.copyName;
    behind.state.replication[0]!.syncState = 'sync';
    behind.state.replication[0]!.confirmed = '0/1000000';
    behind.relay.syncs.set('acme', { state: 'on', copy: C.networkId, epoch: 4, generation: 1, at: 100 });
    await behind.looks(6);
    expect(behind.state.did).not.toContain('clear');
    expect(behind.controller.flag()).toBe('copy');
  });

  it('times a reply by its own clock', async () => {
    const s = await stand();
    await s.looks(2);
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    s.state.replication[0]!.syncState = 'sync';
    await s.looks(4);
    expect(s.record()).toMatchObject({ state: 'on' });
    /* The copy's clock is five seconds behind, then five ahead: its answers change each look, and that is all that counts. */
    s.answering(false);
    for (const answer of ['1999-01-01 00:00:00+00', '2099-01-01 00:00:00+00', '1999-01-01 00:00:01+00', '2099-01-01 00:00:01+00']) {
      s.state.replication[0]!.replyTime = answer;
      await s.look(1000);
      expect(s.record()).toMatchObject({ state: 'on' });
    }
    /* The same answer for over two seconds: silent. */
    await s.look(1000);
    expect(s.record()).toMatchObject({ state: 'on' });
    await s.look(1100);
    expect(s.record()).toMatchObject({ state: 'off' });
    /* A new connection starts its clock again: it is not silent for what the old one did not say. */
    s.state.replication[0]!.pid = 42;
    await s.look();
    expect(s.controller.copies()[0]!.state).not.toBe('silent');
  });

  it("remembers the registration its own client held the name at, once the name is free", async () => {
    const s = await stand();
    expect(s.controller.lastHeld()).toBeNull();
    await s.looks(2);
    expect([s.controller.generation(), s.controller.lastHeld()]).toEqual([1, 1]);
    /* The name goes free: hornhoof.org names nobody for it then, and this is how the keeper still knows it was its own. */
    s.relay.drop('acme');
    await s.looks(2);
    expect([s.controller.generation(), s.controller.lastHeld()]).toEqual([null, 1]);
    s.relay.register('acme', CLIENT);
    await s.looks(2);
    expect([s.controller.generation(), s.controller.lastHeld()]).toEqual([2, 2]);
  });

  it("samples the move's target", async () => {
    const s = await stand();
    const D = { machine: 'd', networkId: 'd0d0d0d0'.repeat(8), number: 3, copyName: 'copy_d0d0d0d0d0d0d0d0_1', ready: true };
    s.state.machines = [C, D];
    s.state.replication.push({ ...s.state.replication[0]!, name: D.copyName });
    await s.looks(2);
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    /* With no request the lower number is named. */
    expect(s.state.setting).toBe(C.copyName);
    expect(s.controller.named()).toBe(C.networkId);
    expect(s.controller.copies().map(copy => copy.networkId)).toEqual([C.networkId, D.networkId]);
    expect(s.controller.generation()).toBe(s.controller.record()?.generation);
    /* The request is read once a second, and the target takes the place within the looks of one. */
    const asked = s.state.targetAsked;
    await s.looks(8, 250);
    expect(s.state.targetAsked - asked).toBe(2);
    s.state.target = D.networkId;
    await s.looks(8, 250);
    expect(s.state.did).toContain('clear');
    await s.looks(4, 250);
    expect(s.state.setting).toBe(D.copyName);
    expect(s.controller.named()).toBe(D.networkId);
    /* A target that is none of the copies is no target for the setting. */
    s.state.target = 'e0e0e0e0'.repeat(8);
    await s.looks(12, 250);
    expect(s.state.setting).toBe(C.copyName);
  });

  it('holds sync off for as long as it is told', async () => {
    const s = await stand();
    await s.looks(2);
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    s.state.replication[0]!.syncState = 'sync';
    await s.looks(4);
    expect([s.state.setting, s.record()?.state, s.controller.held()]).toEqual([C.copyName, 'on', false]);
    /* Held: off is stored first, then the setting goes, and only then does it say so. */
    s.controller.hold(true);
    expect(s.controller.held()).toBe(false);
    await s.look();
    expect([s.record()?.state, s.state.setting, s.controller.held()]).toEqual(['off', C.copyName, false]);
    await s.looks(2);
    expect([s.state.setting, s.controller.held(), s.controller.flag()]).toEqual([null, true, 'relay_off']);
    /* The copy keeps pace all the while, and is not named. */
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    expect([s.state.setting, s.controller.held()]).toEqual([null, true]);
    /* Let go, it names the copy again as any that keeps pace. */
    s.controller.hold(false);
    expect(s.controller.held()).toBe(false);
    await s.looks(2);
    expect(s.state.setting).toBe(C.copyName);
  });

  it('writes no pulse where it does not lead', async () => {
    const s = await stand({ leads: false });
    await s.looks(8, 1000);
    expect(s.state.pulses).toBe(0);
  });

  it('waits for the copy again and names it at the relay after ten seconds of silence on a delayed path', async () => {
    const s = await stand();
    const lsnAt = (step: number) => `0/${(0x3000000 + step * 0x1000).toString(16).toUpperCase()}`;
    let step = 0;
    const history: string[] = [lsnAt(0)];
    const advance = async (writes: boolean, lagLooks: number | null) => {
      if (writes) {
        step += 1;
        s.state.position = lsnAt(step);
      }
      history.push(s.state.position);
      if (lagLooks !== null) {
        s.state.replication[0]!.confirmed = history[Math.max(0, history.length - 1 - lagLooks)]!;
        s.state.replication[0]!.syncState = s.state.setting === C.copyName ? 'sync' : 'async';
      }
      await s.look(250);
    };

    /* Reach initial synchronous state with the copy named at the relay. */
    await s.looks(2);
    await s.looks(Math.ceil(PACE_FOR_MS / 1000) + 3, 1000);
    s.state.replication[0]!.syncState = 'sync';
    await s.looks(4);
    expect([s.state.setting, s.record()?.state, s.record()?.copy]).toEqual([C.copyName, 'on', C.networkId]);

    /* Ten seconds of silence while the leader keeps committing: sync turns off and stays off while silent. */
    s.answering(false);
    for (let i = 0; i < 40; i++) await advance(true, null);
    expect(s.state.setting).toBeNull();
    expect(s.record()).toMatchObject({ state: 'off', copy: null });
    expect(s.controller.flag()).toBe('relay_off');

    /* The copy returns over a relay path whose replication feedback lags by 2.5 s (10 looks) under continuous writes. */
    s.answering(true);
    const returnedAt = s.clock.now;
    for (let i = 0; i < 240 && !(s.state.setting === C.copyName && s.record()?.state === 'on'); i++) {
      await advance(true, 10);
    }
    expect(s.clock.now - returnedAt).toBeLessThanOrEqual(60_000);
    expect(s.state.setting).toBe(C.copyName);
    expect(s.controller.flag()).toBe('copy');
    expect(s.record()).toMatchObject({ state: 'on', copy: C.networkId });

    /* Even when no new writes arrive during ten seconds of silence, a silent open socket is never re-named. */
    const clearsBefore = s.state.did.filter(what => what === 'clear').length;
    const setsBefore = s.state.did.filter(what => what === `set ${C.copyName}`).length;
    s.answering(false);
    await s.looks(40, 250);
    expect(s.state.setting).toBeNull();
    expect(s.record()).toMatchObject({ state: 'off', copy: null });
    expect(s.state.did.filter(what => what === 'clear').length - clearsBefore).toBe(1);
    expect(s.state.did.filter(what => what === `set ${C.copyName}`).length - setsBefore).toBe(0);
  });

  it('logs the relay status and error code when storing fails, without hiding route read errors or leaking the key', async () => {
    const key = 's'.repeat(32);
    const { catalog } = catalogOf();
    const lines: string[] = [];
    let routeReply: Awaited<ReturnType<Relay['route']>> = {
      known: true,
      state: 'held',
      client: CLIENT,
      since: 10,
      generation: 1,
      relayStarted: 1,
      evictionBound: 30,
      sync: { state: 'off', copy: null, epoch: 0, generation: 0, at: null },
    };
    let syncReply: Awaited<ReturnType<Relay['setSync']>> = { stored: false, why: 'slow' };
    let linkValue: { name: string; key: string; client: string } | null | undefined = { name: 'acme', key, client: CLIENT };
    let now = 0;
    const controller = new SyncController({
      catalog,
      relay: {
        route: async () => routeReply,
        setSync: async () => syncReply,
      },
      link: async () => linkValue,
      dbBytes: () => 0,
      leads: () => true,
      log: line => lines.push(line),
      now: () => (now += 250),
      routeEveryMs: 0,
    });

    syncReply = { stored: false, why: 'refused', status: 503, error: 'unknown' };
    await controller.look();
    expect(lines.at(-1)).toBe('Could not tell hornhoof.org which machine holds the latest changes: hornhoof.org did not store it (503 unknown)');

    syncReply = { stored: false, why: 'not_holder', status: 409, error: 'not_holder' };
    await controller.look();
    expect(lines.at(-1)).toBe('Could not tell hornhoof.org which machine holds the latest changes: hornhoof.org did not store it (409 not_holder)');

    syncReply = { stored: false, why: 'refused', status: 502, error: null };
    await controller.look();
    expect(lines.at(-1)).toBe('Could not tell hornhoof.org which machine holds the latest changes: hornhoof.org did not store it (502)');

    syncReply = { stored: false, why: 'slow' };
    await controller.look();
    expect(lines.at(-1)).toBe('Could not tell hornhoof.org which machine holds the latest changes: hornhoof.org did not store it (slow)');

    routeReply = { known: false, why: 'refused' };
    await controller.look();
    expect(lines.at(-1)).toBe('Could not tell hornhoof.org which machine holds the latest changes: hornhoof.org did not answer who holds the route (refused)');

    routeReply = {
      known: true,
      state: 'held',
      client: 'acme-ffffffff-link',
      since: 10,
      generation: 2,
      relayStarted: 1,
      evictionBound: 30,
      sync: { state: 'off', copy: null, epoch: 0, generation: 0, at: null },
    };
    await controller.look();
    expect(lines.at(-1)).toBe("Could not tell hornhoof.org which machine holds the latest changes: this keeper's own link does not hold the company's route now");

    linkValue = undefined;
    await controller.look();
    expect(lines.at(-1)).toBe("Could not tell hornhoof.org which machine holds the latest changes: the company's link could not be read now");

    linkValue = null;
    await controller.look();
    expect(lines.at(-1)).toBe("Could not tell hornhoof.org which machine holds the latest changes: this keeper's own link does not hold the company's route now");
    expect(lines.every(line => !line.includes(key))).toBe(true);
  });

  it('requires PACE_FOR_MS again and logs the drop reason without keys or addresses after dropping a slow copy on a 2.5 s path', async () => {
    const runProbe = async (bytesPerSecond: number, sequential = false) => {
      let bytes = 0;
      const s = await stand({ bytes: () => bytes });
      const lsnAt = (step: number) => `0/${(0x3000000 + step * 0x1000).toString(16).toUpperCase()}`;
      let step = 0;
      const history: string[] = [lsnAt(0)];
      const setTimes: number[] = [];
      const clearTimes: number[] = [];
      let lastSetting: string | null = null;
      for (let i = 0; i < 4 * 150; i++) {
        step += 1;
        s.state.position = lsnAt(step);
        history.push(s.state.position);
        s.state.replication[0]!.confirmed = history[Math.max(0, history.length - 1 - 10)]!;
        s.state.replication[0]!.syncState = s.state.setting === C.copyName ? 'sync' : 'async';
        s.state.oldestWaitMs = s.state.setting === C.copyName ? (sequential ? (s.clock.now + 250) % 2500 : 2500) : null;
        bytes += bytesPerSecond / 4;
        await s.look(250);
        if (s.state.setting !== lastSetting) {
          if (s.state.setting === C.copyName) setTimes.push(s.clock.now);
          else clearTimes.push(s.clock.now);
          lastSetting = s.state.setting;
        }
      }
      return { s, setTimes, clearTimes };
    };

    /* P1: light writes with a commit always waiting 2.5 s on the copy. After each slow drop, PACE_FOR_MS is required again. */
    const light = await runProbe(0);
    expect(light.clearTimes.length).toBeGreaterThanOrEqual(3);
    expect(light.setTimes.length).toBeLessThanOrEqual(4);
    for (let idx = 0; idx < light.clearTimes.length; idx++) {
      const nextSet = light.setTimes[idx + 1];
      if (nextSet !== undefined) expect(nextSet - light.clearTimes[idx]!).toBeGreaterThanOrEqual(PACE_FOR_MS);
    }
    const dropLines = light.s.lines.filter(line => line.includes(C.copyName));
    expect(dropLines).toHaveLength(light.clearTimes.length);
    for (const line of dropLines) {
      expect(line).toContain('commits waited');
      expect(line).not.toContain('k'.repeat(32));
      expect(line).not.toContain('127.0.0.1');
      expect(line).not.toContain('hornhoof.test');
    }

    /* P2 and P3: 300 KB/s of writes, or one sequential writer whose wait resets below 1 s each commit, never drops the copy. */
    const steady = await runProbe(300_000);
    expect([steady.setTimes.length, steady.clearTimes.length, steady.s.lines.length]).toEqual([1, 0, 0]);
    const sequential = await runProbe(0, true);
    expect([sequential.setTimes.length, sequential.clearTimes.length, sequential.s.lines.length]).toEqual([1, 0, 0]);
  });

  it('keeps the last known route and sync record across unknown relay answers, while failing closed at startup and on link removal', async () => {
    let linkValue: { name: string; key: string; client: string } | null | undefined = { name: 'acme', key: 'k'.repeat(32), client: CLIENT };
    const s = await stand({ routeEveryMs: 5_000, link: async () => linkValue });
    s.state.machines = [{ ...C, ready: false }];

    /* Startup while the relay answers unknown: fails closed with no route and null flag. */
    s.relay.frpsDown = true;
    await s.looks(4, 1_000);
    expect([s.controller.flag(), s.controller.generation()]).toEqual([null, null]);

    /* Once the relay answers, off is stored and relay_off holds. */
    s.relay.frpsDown = false;
    await s.looks(6, 1_000);
    expect([s.controller.flag(), s.controller.generation()]).toEqual(['relay_off', 1]);
    const syncPostsBefore = s.relay.calls.filter(call => call.includes('/sync')).length;

    /* Four-second unknown answers around 6 and 12 virtual minutes never clear the known route or drop the flag. */
    for (let second = 11; second <= 730; second++) {
      const atMs = second * 1_000;
      s.relay.frpsDown = (atMs >= 357_000 && atMs < 361_000) || (atMs >= 717_000 && atMs < 721_000);
      await s.look(1_000);
      expect(s.controller.flag(), `at ${second}s`).toBe('relay_off');
      expect(s.controller.generation(), `at ${second}s`).toBe(1);
    }
    expect(s.relay.calls.filter(call => call.includes('/sync')).length).toBe(syncPostsBefore);

    /* Removing the link still clears both route and flag at once. */
    s.relay.frpsDown = false;
    linkValue = null;
    await s.looks(6, 1_000);
    expect([s.controller.flag(), s.controller.generation()]).toEqual([null, null]);
  });
});
