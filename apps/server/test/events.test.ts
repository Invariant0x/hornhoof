import { eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { agentEvents, agents, companies, departments, jobs, people, subscriptions } from '../src/db/schema.js';
import { only } from '../src/db/selections.js';
import { appendEvent, publishEvent } from '../src/modules/events/store.js';
import { as, connectNode, invitePerson, listen, openStream, setUpCompany, testApp, until } from './helpers.js';
import { prepareSharedDatabase } from './helpers-db.js';

await prepareSharedDatabase();

const NODE_KEY = 'k'.repeat(40);
/* A ping that never comes during a test, the longest a timer takes: the stream follows a change at once or not at all. */
const NO_PING_MS = '2147483647';

async function company(env: NodeJS.ProcessEnv = {}) {
  const { app, db } = await testApp({ NODE_KEY, ...env });
  const url = await listen(app);
  const ceo = await setUpCompany(app);
  const [orchestrator] = await db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
  const [acme] = await db.select().from(companies);
  return { app, db, url, ceo, orchestrator: orchestrator!, companyId: acme!.id };
}

describe('GET /api/stream', () => {
  it('refuses a signed-out request', async () => {
    const { app } = await company();
    const stream = await openStream(app);
    expect(stream.res.status).toBe(401);
  });

  it('sends the orchestrator\'s conversation to people who see the whole company', async () => {
    const { app, ceo, orchestrator, companyId } = await company();
    /* A stream hears from its headers on: the server listens to the bus in the same step as it sends them. */
    const stream = await openStream(app, ceo);
    expect(stream.res.headers.get('content-type')).toContain('text/event-stream');
    await appendEvent(app.ctx, { companyId, agentId: orchestrator.id, kind: 'text', data: { text: 'What does Acme sell?' } });
    await until(() => stream.messages.some(m => m.type === 'agent_event'));
    expect(stream.messages.find(m => m.type === 'agent_event')).toMatchObject({
      agentId: orchestrator.id,
      event: { kind: 'text', data: { text: 'What does Acme sell?' }, jobId: null, person: null, seq: expect.any(Number) },
    });
    stream.close();
  });

  it('keeps no machine command in a conversation, only the command with its code hidden', async () => {
    const { app, db, orchestrator, companyId } = await company();
    const command = 'curl -fsSL https://hq.acme.com/install.sh | bash -s -- --join Ab3_x-9Zq';
    const event = await appendEvent(app.ctx, { companyId, agentId: orchestrator.id, kind: 'tool_result', data: { text: `Run: ${command}`, nested: [{ line: command }] } });
    const hidden = 'curl -fsSL https://hq.acme.com/install.sh | bash -s -- --join [hidden]';
    expect(event.data).toEqual({ text: `Run: ${hidden}`, nested: [{ line: hidden }] });
    expect(JSON.stringify((await db.select(only(agentEvents, 'data')).from(agentEvents)).map(r => r.data))).not.toContain('Ab3_x-9Zq');
  });

  it('keeps a join code hidden when a password label comes before it, in English and in Russian', async () => {
    const { app, db, orchestrator, companyId } = await company();
    for (const text of ['password: --join Q7w_e-4Rt', 'пароль=--join Q7w_e-4Rt']) {
      const event = await appendEvent(app.ctx, { companyId, agentId: orchestrator.id, kind: 'text', data: { text } });
      expect(JSON.stringify(event.data), text).not.toContain('Q7w_e-4Rt');
    }
    expect(JSON.stringify((await db.select(only(agentEvents, 'data')).from(agentEvents)).map(r => r.data))).not.toContain('Q7w_e-4Rt');
  });

  it("keeps an assistant's whole conversation out of a message with no envelope, in the window and in the stream", async () => {
    const { app, db, ceo, orchestrator, companyId } = await company();
    const stream = await openStream(app, ceo);
    const whole = 'Max: the whole private conversation';
    const [row] = await db.insert(agentEvents).values({ companyId, agentId: orchestrator.id, kind: 'message', data: { text: 'Hi', _fresh: whole } }).returning();
    await publishEvent(app.ctx, companyId, orchestrator.id, row!.id);
    await until(() => stream.messages.some(m => m.type === 'agent_event'));
    expect(stream.messages.find(m => m.type === 'agent_event')).toMatchObject({ event: { seq: row!.seq, kind: 'message', data: { text: 'Hi' } } });
    const shown = (await app.inject({ url: `/api/agents/${orchestrator.id}/events`, ...as(ceo) })).json().events as { seq: number; data: unknown }[];
    expect(shown.find(e => e.seq === row!.seq)?.data).toEqual({ text: 'Hi' });
    expect(JSON.stringify(shown)).not.toContain(whole);
    expect(JSON.stringify(stream.messages)).not.toContain(whole);
    stream.close();
  });

  it('keeps the conversation from a department head but tells them the org changed', async () => {
    const { app, db, ceo, orchestrator, companyId } = await company();
    const [sales] = await db.insert(departments).values({ companyId, name: 'Sales', roleCode: 'SAL' }).returning();
    const head = await invitePerson(app, ceo, { name: 'Maria', email: 'maria@acme.com', access: { departments: [sales!.id] } });
    const stream = await openStream(app, head);
    await appendEvent(app.ctx, { companyId, agentId: orchestrator.id, kind: 'text', data: { text: 'secret plans' } });
    app.ctx.bus.publish(companyId, { type: 'org' });
    await until(() => stream.messages.some(m => m.type === 'org'));
    expect(stream.messages.map(m => m.type)).toEqual(['org']);
    stream.close();
  });

  it('ends open streams first when the server shuts down, so it does not wait for them', async () => {
    const { app } = await testApp();
    await listen(app);
    const ceo = await setUpCompany(app);
    const stream = await openStream(app, ceo);
    /* Were it to wait for the stream, which nothing else ends, the close would never come. */
    await app.close();
    await until(() => stream.ended());
  });

  /* Only the ping finds a person disabled where nothing told the stream, as a restore or another server's write does. Its
     interval goes only as far as the test moves it. */
  it('ends the stream of a person who was disabled, at the next ping', async () => {
    const { app, db, ceo, companyId } = await company();
    const [sales] = await db.insert(departments).values({ companyId, name: 'Sales', roleCode: 'SAL' }).returning();
    const head = await invitePerson(app, ceo, { name: 'Maria', email: 'maria@acme.com', access: { departments: [sales!.id] } });
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    onTestFinished(() => { vi.useRealTimers(); });
    const stream = await openStream(app, head);
    await db.update(people).set({ status: 'disabled' }).where(eq(people.email, 'maria@acme.com'));
    await vi.advanceTimersByTimeAsync(app.ctx.config.streamPingMs - 1);
    expect(stream.ended()).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    await until(() => stream.ended());
  });

  it('ends the stream of a person who was disabled at once, without waiting for the ping', async () => {
    const { app, db, ceo, companyId } = await company({ STREAM_PING_MS: NO_PING_MS });
    const [sales] = await db.insert(departments).values({ companyId, name: 'Sales', roleCode: 'SAL' }).returning();
    const head = await invitePerson(app, ceo, { name: 'Maria', email: 'maria@acme.com', access: { departments: [sales!.id] } });
    const stream = await openStream(app, head);
    const maria = (await app.inject({ url: '/api/people', ...as(ceo) })).json().people.find((p: { name: string }) => p.name === 'Maria');
    expect((await app.inject({ method: 'PATCH', url: `/api/people/${maria.id}`, payload: { status: 'disabled' }, ...as(ceo) })).statusCode).toBe(200);
    await until(() => stream.ended());
  });

  it("stops sending a department's news to a person at once when they no longer reach it", async () => {
    const { app, db, ceo, companyId } = await company({ STREAM_PING_MS: NO_PING_MS });
    const [sales] = await db.insert(departments).values({ companyId, name: 'Sales', roleCode: 'SAL' }).returning();
    const [support] = await db.insert(departments).values({ companyId, name: 'Support', roleCode: 'SUP' }).returning();
    const head = await invitePerson(app, ceo, { name: 'Maria', email: 'maria@acme.com', access: { departments: [sales!.id] } });
    const stream = await openStream(app, head);
    const maria = (await app.inject({ url: '/api/people', ...as(ceo) })).json().people.find((p: { name: string }) => p.name === 'Maria');
    await app.inject({ method: 'PATCH', url: `/api/people/${maria.id}`, payload: { access: { departments: [support!.id] } }, ...as(ceo) });
    /* The change's own word that the org changed comes once the stream looked at her again, so what follows goes by her new
       reach. */
    await until(() => stream.messages.some(m => m.type === 'org'));
    app.ctx.bus.publish(companyId, { type: 'requests', spot: { departmentId: sales!.id } });
    app.ctx.bus.publish(companyId, { type: 'requests', spot: { departmentId: support!.id } });
    await until(() => stream.messages.some(m => m.type === 'requests'));
    /* The change itself tells everyone to fetch the map again, as owners of decisions may move with it. */
    expect(stream.messages).toEqual([{ type: 'org' }, { type: 'requests', spot: { departmentId: support!.id } }]);
    stream.close();
  });

  /* The log says who ended a stream, so a page that showed no connection can be traced to its cause (#2262). */
  async function logged(env: NodeJS.ProcessEnv) {
    const lines: string[] = [];
    const { app, db } = await testApp({ NODE_KEY, ...env }, { level: 'info', stream: { write: (line: string) => void lines.push(line) } });
    await listen(app);
    const ceo = await setUpCompany(app);
    const closes = () => lines.map(line => JSON.parse(line) as Record<string, unknown>).filter(line => line.msg === 'A stream closed.');
    return { app, db, ceo, closes };
  }

  it('writes to the log why each stream closed: the page left, the person lost access, or the server closes', async () => {
    const { app, db, ceo, closes } = await logged({ STREAM_PING_MS: NO_PING_MS });
    const left = await openStream(app, ceo);
    left.close();
    await until(() => closes().length === 1);
    expect(closes()[0]).toMatchObject({ level: 30, why: 'page_left', overLink: false, openMs: expect.any(Number) });

    const [sales] = await db.insert(departments).values({ companyId: (await db.select().from(companies))[0]!.id, name: 'Sales', roleCode: 'SAL' }).returning();
    const head = await invitePerson(app, ceo, { name: 'Maria', email: 'maria@acme.com', access: { departments: [sales!.id] } });
    const disabled = await openStream(app, head);
    const maria = (await app.inject({ url: '/api/people', ...as(ceo) })).json().people.find((p: { name: string }) => p.name === 'Maria');
    await app.inject({ method: 'PATCH', url: `/api/people/${maria.id}`, payload: { status: 'disabled' }, ...as(ceo) });
    await until(() => disabled.ended() && closes().length === 2);
    expect(closes()[1]).toMatchObject({ level: 30, why: 'access_ended' });

    const last = await openStream(app, ceo);
    await app.close();
    await until(() => last.ended() && closes().length === 3);
    expect(closes()[2]).toMatchObject({ level: 30, why: 'server_closing' });
  });

  it('writes the failure of a check that ended a stream, as of a database that did not answer', async () => {
    const { app, ceo, closes } = await logged({});
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    onTestFinished(() => { vi.useRealTimers(); });
    const stream = await openStream(app, ceo);
    const failing = vi.spyOn(app.ctx.db, 'select').mockImplementationOnce(() => { throw new Error('terminating connection due to transaction timeout'); });
    onTestFinished(() => { failing.mockRestore(); });
    await vi.advanceTimersByTimeAsync(app.ctx.config.streamPingMs);
    await until(() => stream.ended() && closes().length === 1);
    expect(closes()[0]).toMatchObject({ level: 40, why: 'check_failed', err: { message: 'terminating connection due to transaction timeout' } });
  });

  /* A page hidden at once ends its stream while the person is still looked at, before anything listens for its end (#2262). */
  it('keeps nothing for a stream whose page left while the person was looked at, and says it left', async () => {
    const lines: string[] = [];
    const { app } = await testApp({ NODE_KEY, STREAM_PING_MS: NO_PING_MS }, { level: 'info', stream: { write: (line: string) => void lines.push(line) } });
    let arrived!: () => void, release!: () => void, gone!: Promise<unknown>;
    const there = new Promise<void>(done => { arrived = done; });
    const held = new Promise<void>(done => { release = done; });
    app.addHook('preHandler', async (req, reply) => {
      if (req.url !== '/api/stream') return;
      gone = new Promise(done => reply.raw.once('close', done));
      arrived();
      await held;
    });
    const base = (await listen(app)).replace('ws://', 'http://').replace('/api/nodes/socket', '');
    const ceo = await setUpCompany(app);
    const closes = () => lines.map(line => JSON.parse(line) as Record<string, unknown>).filter(line => line.msg === 'A stream closed.');
    let heard = false;
    const subscribe = app.ctx.bus.subscribe.bind(app.ctx.bus);
    vi.spyOn(app.ctx.bus, 'subscribe').mockImplementation((companyId, fn) => { heard = true; return subscribe(companyId, fn); });
    const page = new AbortController();
    const asked = fetch(`${base}/api/stream`, { headers: { cookie: `hh_session=${ceo}` }, signal: page.signal }).catch(() => null);
    await there;
    page.abort();
    await asked;
    await gone;
    release();
    await until(() => closes().length > 0 || heard);
    expect(heard).toBe(false);
    expect(closes()).toEqual([expect.objectContaining({ level: 30, why: 'page_left' })]);
  });

  it('counts an agent with a running conversation as working, on the map and in the stream', async () => {
    const { app, db, url, ceo, orchestrator, companyId } = await company();
    const [sub] = await db.select().from(subscriptions);
    const [job] = await db
      .insert(jobs)
      .values({ companyId, subscriptionId: sub!.id, agentId: orchestrator.id, kind: 'conversation', prompt: 'hi', timeoutMs: 900000 })
      .returning();
    const stream = await openStream(app, ceo);
    const builtin = await connectNode(url, NODE_KEY);
    builtin.send({ type: 'hello', version: '0.3.0', loggedIn: true, running: [job!.id] });
    builtin.send({ type: 'job.started', jobId: job!.id });
    await until(() => stream.messages.some(m => m.type === 'working'));
    expect(stream.messages.find(m => m.type === 'working')).toEqual({ type: 'working', working: 1 });
    expect((await app.inject({ url: '/api/org', ...as(ceo) })).json().agents).toMatchObject({ working: 1 });
    builtin.send({ type: 'job.done', jobId: job!.id, ok: true, sessionId: 's', result: 'ok', tail: '', error: null });
    await until(() => stream.messages.some(m => m.type === 'working' && m.working === 0));
    builtin.close();
    stream.close();
  });
});
