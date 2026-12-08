import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { orchestratorHeaders } from '../src/auth/internal.js';
import { hashToken } from '../src/crypto/tokens.js';
import { agents, companies, jobs, machines, people, sessions, subscriptions } from '../src/db/schema.js';
import { aclCompany } from './agent-view-company.js';
import { as } from './helpers.js';

const SINCE = '2026-11-24T20:00:00.000Z';
const OLD_DB = 'hornhoof_old_20261124t183000';
const OLD_DB_TWO = 'hornhoof_old_20261124t190000';
const from = (id: string) => ({ remoteAddress: '127.0.0.1', headers: { 'x-hornhoof-via': id, 'x-hornhoof-keeper': '1' } });

async function cards(c: Awaited<ReturnType<typeof aclCompany>>, token: string, query = '') {
  const answer = await c.app.inject({ url: `/api/requests${query}`, ...as(token) });
  expect(answer.statusCode).toBe(200);
  return answer.json<{ copyGaveUp?: unknown[] }>().copyGaveUp ?? [];
}

describe('a copy its keeper gave up', () => {
  it('is one card for the machine owner and the CEO until the keeper says anything else, and refreshes the screens', async () => {
    const c = await aclCompany({ TUNNEL_HOST: 'localhost', HORNHOOF_MACHINE_ID: 'a1b2c3d4'.repeat(4) });
    const [copy, other] = await c.db.insert(machines).values([
      { companyId: c.companyId, personId: c.ids.bob, machineKey: 'copy-key-12345', hostname: 'Replica', role: 'data' },
      { companyId: c.companyId, personId: c.ids.bob, machineKey: 'other-key-12345', hostname: 'Other', role: 'data' },
    ]).returning();
    const report = async (machine: string, copyBody: object) => {
      const answer = await c.app.inject({ method: 'POST', url: '/api/network/report', ...from(machine), payload: { copy: copyBody } });
      expect(answer.statusCode).toBe(204);
    };
    const stopped = { state: 'stopped', progress: null, at: null, error: 'apply', name: 'copy_0123456789abcdef_5', old: null, gaveUp: { since: SINCE, attempts: 4, why: 'failed' } };
    const events: string[] = [];
    const unsub = c.app.ctx.bus.subscribe(c.companyId, event => { if (event.type === 'requests') events.push(event.type); });
    try {
      expect(await cards(c, c.tokens.ceo)).toEqual([]);
      await report(copy!.id, stopped);
      expect(events).toContain('requests');
      const card = { id: copy!.id, hostname: 'Replica', since: SINCE, attempts: 4, why: 'failed' };
      for (const token of [c.tokens.ceo, c.tokens.bob]) expect(await cards(c, token)).toEqual([card]);
      for (const token of [c.tokens.ann, c.tokens.wes, c.tokens.clara]) expect(await cards(c, token)).toEqual([]);
      expect(await cards(c, c.tokens.ceo, `?person=${c.ids.ann}`)).toEqual([]);
      /* The same word again changes nothing, and refreshes nothing. */
      events.length = 0;
      await report(copy!.id, stopped);
      expect(events).not.toContain('requests');
      /* A copy that stops for a path too weak is a card of its own kind, and one machine's word is no other's. */
      await report(other!.id, { ...stopped, name: 'copy_fedcba9876543210_2', gaveUp: { since: SINCE, attempts: 0, why: 'slow' } });
      expect((await cards(c, c.tokens.ceo)).map(one => (one as { why: string }).why).sort()).toEqual(['failed', 'slow']);
      /* The keeper makes a copy again: the card goes, and the screens are asked to look. */
      events.length = 0;
      await report(copy!.id, { state: 'making', progress: 0, at: null, error: null, name: 'copy_0123456789abcdef_5', old: null });
      expect(events).toContain('requests');
      expect((await cards(c, c.tokens.ceo)).map(one => (one as { id: string }).id)).toEqual([other!.id]);
      expect(await cards(c, c.tokens.bob)).toEqual([expect.objectContaining({ id: other!.id })]);
    } finally {
      unsub();
    }
  });

  it('surfaces an unreadable copy-state.json as why="state" and delivers each retry press once without sticking when the file stays unreadable (#2411)', async () => {
    const c = await aclCompany({ TUNNEL_HOST: 'localhost', HORNHOOF_MACHINE_ID: 'a1b2c3d4'.repeat(4) });
    const [copy] = await c.db.insert(machines).values({
      companyId: c.companyId, personId: c.ids.bob, machineKey: 'state-copy-12345', hostname: 'StateReplica', role: 'data', networkId: '99'.repeat(32),
    }).returning();
    const stateStopped = { state: 'stopped', progress: null, at: null, error: 'setup', name: null, old: null, stopped: { why: 'state', since: SINCE } };
    const report = (body: object) => c.app.inject({ method: 'POST', url: '/api/network/report', ...from(copy!.id), payload: { copy: body } });
    const peers = () => c.app.inject({ url: '/api/network/peers', ...from(copy!.id) });
    const retry = (who: object) => c.app.inject({ method: 'POST', url: `/api/machines/${copy!.id}/copy/retry`, ...who });

    expect((await report(stateStopped)).statusCode).toBe(204);
    const expected = [{ id: copy!.id, hostname: 'StateReplica', since: SINCE, attempts: 0, why: 'state' }];
    expect(await cards(c, c.tokens.ceo)).toEqual(expected);
    expect(await cards(c, c.tokens.bob)).toEqual(expected);
    expect(await cards(c, c.tokens.ann)).toEqual([]);

    const [orchestrator] = await c.db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    expect((await cards(c, c.tokens.ceo)).length).toBe(1);
    const viaOrch = await c.app.inject({ url: '/api/requests', headers: orchestratorHeaders(c.ids.ceo, orchestrator!.id) });
    expect(viaOrch.json<{ copyGaveUp?: unknown[] }>().copyGaveUp ?? []).toEqual([]);

    /* First CEO retry press delivers retry: true on /api/network/peers, then clears after the keeper reports back still parked. */
    expect((await retry(as(c.tokens.ceo))).statusCode).toBe(204);
    expect((await peers()).json<{ copy?: { retry?: boolean } }>().copy?.retry).toBe(true);
    expect((await report(stateStopped)).statusCode).toBe(204);
    expect((await peers()).json<{ copy?: { retry?: boolean } }>().copy?.retry).toBeUndefined();

    /* A second CEO retry press delivers retry: true again. */
    expect((await retry(as(c.tokens.ceo))).statusCode).toBe(204);
    expect((await peers()).json<{ copy?: { retry?: boolean } }>().copy?.retry).toBe(true);
  });

  it('shows kept hornhoof_old_<stamp> databases to the CEO and machine owner and allows permanent deletion only by a human CEO or owner (#2411)', async () => {
    const c = await aclCompany({ TUNNEL_HOST: 'localhost', HORNHOOF_MACHINE_ID: 'a1b2c3d4'.repeat(4) });
    const [box] = await c.db.insert(machines).values({
      companyId: c.companyId, personId: c.ids.bob, machineKey: 'old-db-box-12345', hostname: 'OldDbBox', kind: 'computer', role: 'data', networkId: '88'.repeat(32),
    }).returning();
    const oldDatabases = [
      { name: OLD_DB, bytes: 15_728_640, createdAt: '2026-11-24T18:30:00.000Z', why: 'unmarked' },
      { name: OLD_DB_TWO, bytes: 41_943_040, createdAt: '2026-11-24T19:00:00.000Z', why: 'upgraded' },
      { name: 'hornhoof_old_20261120t090000', bytes: 67_108_864, createdAt: '2026-11-20T09:00:00.000Z', why: 'led' },
    ];
    const report = (dbs: unknown[]) => c.app.inject({ method: 'POST', url: '/api/network/report', ...from(box!.id), payload: { oldDatabases: dbs } });
    const peers = () => c.app.inject({ url: '/api/network/peers', ...from(box!.id) });
    const listMachines = (who: object) => c.app.inject({ url: '/api/machines', ...who });
    const drop = (name: string, who: object) =>
      c.app.inject({ method: 'POST', url: `/api/machines/${box!.id}/old-databases/drop`, payload: { name }, ...who });

    expect((await report(oldDatabases)).statusCode).toBe(204);

    /* Both the CEO and Bob (a listed-scope machine owner) see oldDatabases and canDropOldDatabases: true on the machine card. */
    for (const token of [c.tokens.ceo, c.tokens.bob]) {
      const res = await listMachines(as(token));
      expect(res.statusCode).toBe(200);
      const found = res.json<{ machines: { id: string; oldDatabases?: unknown[]; canDropOldDatabases?: boolean }[] }>().machines.find(m => m.id === box!.id);
      expect(found?.oldDatabases).toEqual(oldDatabases);
      expect(found?.canDropOldDatabases).toBe(true);
    }
    /* Wes (whole company, not CEO and not machine owner) and Clara (CEO delegate, not CEO) do not see Bob's oldDatabases. */
    for (const token of [c.tokens.wes, c.tokens.clara]) {
      const res = await listMachines(as(token));
      const found = res.json<{ machines: { id: string; oldDatabases?: unknown[]; canDropOldDatabases?: boolean }[] }>().machines.find(m => m.id === box!.id);
      expect(found?.oldDatabases).toBeUndefined();
      expect(found?.canDropOldDatabases).toBeUndefined();
    }

    const [orchestrator] = await c.db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
    const [head] = await c.db.select().from(agents).where(eq(agents.kind, 'head')).limit(1);
    const [sub] = await c.db.select().from(subscriptions).limit(1);
    const bearerToken = 'orch-bearer-token-2411';
    await c.db.insert(jobs).values({
      companyId: c.companyId, subscriptionId: sub!.id, agentId: orchestrator!.id, kind: 'conversation', prompt: 'x',
      timeoutMs: 60_000, status: 'running', startedAt: new Date(), toolTokenHash: hashToken(bearerToken),
    });

    /* Orchestrator sees canDropOldDatabases: false, and every agent or non-owner human is refused with 403 (or 401 without session). */
    const orchMachines = await listMachines({ headers: orchestratorHeaders(c.ids.ceo, orchestrator!.id) });
    expect(orchMachines.json<{ machines: { id: string; canDropOldDatabases?: boolean }[] }>().machines.find(m => m.id === box!.id)?.canDropOldDatabases).toBe(false);

    for (const forbidden of [
      as(c.tokens.ann),
      as(c.tokens.wes),
      as(c.tokens.clara),
      as(c.tokens.olga),
      { headers: orchestratorHeaders(c.ids.ceo, orchestrator!.id) },
      { headers: orchestratorHeaders(c.ids.bob, orchestrator!.id) },
      { headers: { authorization: `Bearer ${bearerToken}` } },
      { headers: orchestratorHeaders(c.ids.ceo, head!.id) },
      { headers: orchestratorHeaders(c.ids.bob, head!.id) },
    ]) {
      const res = await drop(OLD_DB, forbidden);
      expect([res.statusCode, res.json<{ error?: { reason?: string } }>().error?.reason]).toEqual([403, 'not_owner']);
    }
    expect((await drop(OLD_DB, { headers: { authorization: 'Bearer worker-or-assistant-key' } })).statusCode).toBe(401);
    expect((await peers()).json<{ dropOld?: string[] }>().dropOld).toBeUndefined();

    /* Exact database name must match what was reported on the machine card, and a database that led cannot be deleted here. */
    const unknownDb = await drop('hornhoof_old_20261124t000000', as(c.tokens.bob));
    expect([unknownDb.statusCode, unknownDb.json<{ error?: { code?: string } }>().error?.code]).toEqual([409, 'conflict']);
    const ledDb = await drop('hornhoof_old_20261120t090000', as(c.tokens.bob));
    expect([ledDb.statusCode, ledDb.json<{ error?: { code?: string } }>().error?.code]).toEqual([409, 'conflict']);

    /* Human machine owner confirms OLD_DB; repeat is idempotent; human CEO confirms OLD_DB_TWO. */
    expect((await drop(OLD_DB, as(c.tokens.bob))).statusCode).toBe(202);
    expect((await drop(OLD_DB, as(c.tokens.bob))).statusCode).toBe(202);
    expect((await drop(OLD_DB_TWO, as(c.tokens.ceo))).statusCode).toBe(202);
    expect((await peers()).json<{ dropOld?: string[] }>().dropOld).toEqual([OLD_DB, OLD_DB_TWO]);

    /* Once the keeper reports OLD_DB gone, only OLD_DB_TWO remains on the order, and repeating OLD_DB stays safe (202). */
    expect((await report([oldDatabases[1]])).statusCode).toBe(204);
    expect((await peers()).json<{ dropOld?: string[] }>().dropOld).toEqual([OLD_DB_TWO]);
    expect((await drop(OLD_DB, as(c.tokens.bob))).statusCode).toBe(202);
    expect((await peers()).json<{ dropOld?: string[] }>().dropOld).toEqual([OLD_DB_TWO]);
  });

  it("refuses a kept old database's deletion and list to an assistant of the CEO or the machine's owner, and to every person of another company (#2411)", async () => {
    const c = await aclCompany({ TUNNEL_HOST: 'localhost', HORNHOOF_MACHINE_ID: 'a1b2c3d4'.repeat(4) });
    const [box] = await c.db.insert(machines).values({
      companyId: c.companyId, personId: c.ids.bob, machineKey: 'guarded-db-box-12345', hostname: 'GuardedBox', kind: 'computer', role: 'data', networkId: '66'.repeat(32),
    }).returning();
    const oldDatabases = [{ name: OLD_DB, bytes: 15_728_640, createdAt: '2026-11-24T18:30:00.000Z', why: 'unmarked' }];
    expect((await c.app.inject({ method: 'POST', url: '/api/network/report', ...from(box!.id), payload: { oldDatabases } })).statusCode).toBe(204);
    const dropOld = async () => (await c.app.inject({ url: '/api/network/peers', ...from(box!.id) })).json<{ dropOld?: string[] }>().dropOld;
    const drop = (who: object) => c.app.inject({ method: 'POST', url: `/api/machines/${box!.id}/old-databases/drop`, payload: { name: OLD_DB }, ...who });
    const listed = async (who: object) => {
      const res = await c.app.inject({ url: '/api/machines', ...who });
      return { status: res.statusCode, box: res.statusCode === 200 ? res.json<{ machines: { id: string }[] }>().machines.find(m => m.id === box!.id) : undefined };
    };

    /* The CEO's and Bob's own assistants, by their keys and by their own agents. */
    const keys: string[] = [];
    for (const owner of ['ceo', 'bob'] as const) {
      const added = await c.app.inject({ method: 'POST', url: '/api/people/assistants', payload: { name: `Ava of ${owner}`, owner: c.ids[owner], program: 'avaclone' }, ...as(c.tokens[owner]) });
      expect(added.statusCode).toBe(201);
      const { key } = (await c.app.inject({ method: 'POST', url: `/api/people/${added.json().person.id}/key`, ...as(c.tokens[owner]) })).json<{ key: string }>();
      keys.push(key);
    }
    const [sub] = await c.db.select().from(subscriptions).limit(1);
    const [assistantAgent] = await c.db.insert(agents).values({ companyId: c.companyId, name: 'Ava', kind: 'assistant', model: '', subscriptionId: sub!.id }).returning();
    for (const who of [
      ...keys.map(key => ({ headers: { authorization: `Bearer ${key}` } })),
      { headers: orchestratorHeaders(c.ids.ceo, assistantAgent!.id) },
      { headers: orchestratorHeaders(c.ids.bob, assistantAgent!.id) },
    ]) {
      expect((await drop(who)).statusCode).toBe(401);
      expect((await listed(who)).status).toBe(401);
    }

    /* Another company's CEO and a person of it with the whole company: this machine does not exist for them. */
    const [other] = await c.db.insert(companies).values({ name: 'Other', singleton: false }).returning();
    const outsiders = await c.db.insert(people).values([
      { companyId: other!.id, name: 'Rita', email: 'rita@other.example', status: 'active', isOwner: true, scopeKind: 'company' },
      { companyId: other!.id, name: 'Sam', email: 'sam@other.example', status: 'active', scopeKind: 'company' },
    ]).returning();
    for (const [index, outsider] of outsiders.entries()) {
      const token = `other-company-session-${index}`;
      await c.db.insert(sessions).values({ personId: outsider.id, tokenHash: hashToken(token), expiresAt: new Date(Date.now() + 3_600_000) });
      const res = await drop(as(token));
      expect([res.statusCode, res.json<{ error?: { reason?: string } }>().error?.reason]).toEqual([404, 'machine_unknown']);
      expect(await listed(as(token))).toEqual({ status: 200, box: undefined });
    }
    expect(await dropOld()).toBeUndefined();

    /* The same ask from Bob, signed in as a person, goes to the machine: the refusals above are not of the setup. */
    expect((await drop(as(c.tokens.bob))).statusCode).toBe(202);
    expect(await dropOld()).toEqual([OLD_DB]);
  });

  it('deletes no kept old database while the machine\'s copy cannot read its state file, and forgets what was asked before (#2411)', async () => {
    const c = await aclCompany({ TUNNEL_HOST: 'localhost', HORNHOOF_MACHINE_ID: 'a1b2c3d4'.repeat(4) });
    const [box] = await c.db.insert(machines).values({
      companyId: c.companyId, personId: c.ids.bob, machineKey: 'parked-db-box-12345', hostname: 'ParkedBox', kind: 'computer', role: 'data', networkId: '77'.repeat(32),
    }).returning();
    const oldDatabases = [{ name: OLD_DB, bytes: 15_728_640, createdAt: '2026-11-24T18:30:00.000Z', why: 'unmarked' }];
    const stateStopped = { state: 'stopped', progress: null, at: null, error: 'setup', name: null, old: null, stopped: { why: 'state', since: SINCE } };
    const making = { state: 'making', progress: 0, at: null, error: null, name: 'copy_7777777777777777_5', old: null };
    const report = (body: object) => c.app.inject({ method: 'POST', url: '/api/network/report', ...from(box!.id), payload: { oldDatabases, ...body } });
    const dropOld = async () => (await c.app.inject({ url: '/api/network/peers', ...from(box!.id) })).json<{ dropOld?: string[] }>().dropOld;
    const canDrop = async () =>
      (await c.app.inject({ url: '/api/machines', ...as(c.tokens.ceo) })).json<{ machines: { id: string; canDropOldDatabases?: boolean }[] }>().machines.find(m => m.id === box!.id)?.canDropOldDatabases;
    const drop = () => c.app.inject({ method: 'POST', url: `/api/machines/${box!.id}/old-databases/drop`, payload: { name: OLD_DB }, ...as(c.tokens.ceo) });

    /* Asked while the copy reads its state file, then the file turns unreadable: the drop is not said any more. */
    expect((await report({ copy: making })).statusCode).toBe(204);
    expect((await drop()).statusCode).toBe(202);
    expect(await dropOld()).toEqual([OLD_DB]);
    expect((await report({ copy: stateStopped })).statusCode).toBe(204);
    expect(await dropOld()).toBeUndefined();

    /* While it stays unreadable, nobody is offered a delete and an ask is refused. */
    expect(await canDrop()).toBe(false);
    const refused = await drop();
    expect([refused.statusCode, refused.json<{ error?: { code?: string } }>().error?.code]).toEqual([409, 'conflict']);
    expect(await dropOld()).toBeUndefined();

    /* Once the copy reads its file again, a person asks again and only then is it said. */
    expect((await report({ copy: making })).statusCode).toBe(204);
    expect(await canDrop()).toBe(true);
    expect(await dropOld()).toBeUndefined();
    expect((await drop()).statusCode).toBe(202);
    expect(await dropOld()).toEqual([OLD_DB]);
  });
});
