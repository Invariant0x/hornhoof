import { randomUUID } from 'node:crypto';
import { eq } from 'drizzle-orm';
import Fastify from 'fastify';
import { describe, expect, it } from 'vitest';
import { agents } from '../src/db/schema.js';
import { serverLog } from '../src/modules/tools/logs.js';
import { company, nextOf } from './test-runs-company.js';

type Company = Awaited<ReturnType<typeof company>>;

/* The node's ask for its log, or a failure at once when the tool answered without asking the node. */
function askedOf(node: Parameters<typeof nextOf>[0], call: Promise<{ text: string }>) {
  return Promise.race([nextOf(node, 'node.log.read'), call.then(r => Promise.reject(new Error(`The tool answered without asking the node: ${r.text}`)))]);
}

/* The orchestrator's running turn, which no person's words started, and its tools. */
async function orchestrator(c: Company) {
  const [me] = await c.db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
  return (await c.turn(me!, null)).call;
}

describe('the orchestrator looks at Hornhoof from outside', () => {
  it('searches and reads the source of the very build that runs, and its tool says which', async () => {
    const c = await company();
    const call = await orchestrator(c);
    const tool = JSON.parse((await call('find_tool', { name: 'source' })).text) as { description: string };
    expect(tool.description).toContain(c.app.ctx.config.version);
    expect(tool.description).toContain(c.app.ctx.config.commit);
    expect(tool.description).toMatch(/how or where/);

    const found = await call('source', { search: 'export const viaOrchestrator' });
    const [, line] = /^apps\/server\/src\/auth\/session\.ts:(\d+): export const viaOrchestrator/m.exec(found.text) ?? [];
    expect(line).toBeDefined();
    expect((await call('source', { path: 'apps/server/src/auth/session.ts', from: Number(line) })).text).toMatch(new RegExp(`^${line}: export const viaOrchestrator`));
    expect((await call('source', { path: 'docs/architecture' })).text).toContain('module-map.md');
    expect((await call('source', { path: 'apps/server/drizzle' })).text).toContain('0001_');
    expect((await call('source', { search: 'build_structure', path: 'templates/skills' })).text).toMatch(/^templates\/skills\/orch-company\.md:\d+: /);
    expect((await call('source', { path: '../../../etc/passwd' })).error).toBe(true);
  });

  it("runs any command in the server's own container, with its output and how it ended", async () => {
    const c = await company();
    const call = await orchestrator(c);
    const ran = await call('shell', { command: 'cd "$(mktemp -d)" && echo patched > file && cat file && echo warned >&2 && exit 3' });
    expect(ran.error).toBe(true);
    expect(ran.text).toMatch(/^Exit code 3\.\n/);
    expect(ran.text).toContain('patched');
    expect(ran.text).toContain('warned');
    expect(await call('shell', { command: 'node --version' })).toEqual({ error: false, text: `Exit code 0.\n${process.version}\n` });
    const long = await call('shell', { command: 'yes | head -c 100000' });
    expect(long.text).toContain('[cut at 30000 characters]');
    const slow = await call('shell', { command: 'sleep 30', timeoutSeconds: 1 });
    expect([slow.error, slow.text]).toEqual([true, 'Stopped after 1 second.\n']);
  });

  it("reads the server's last lines of log", async () => {
    const c = await company();
    const call = await orchestrator(c);
    const marker = `Something to find ${randomUUID()}`;
    Fastify({ logger: { stream: serverLog } }).log.warn(marker);
    expect((await call('logs')).text).toContain(marker);
  });

  it("asks a node for its last lines of log and gives them with its machine's name", async () => {
    const c = await company();
    const box = await c.machine(c.ceo, 'dev-mac');
    const call = await orchestrator(c);
    const asked = call('logs', { node: box.nodeId });
    const ask = await nextOf(box.node, 'node.log.read');
    box.node.send({ type: 'node.log', requestId: ask.requestId, log: 'Node started at 2026-11-16T10:00:00.000Z.\nConnected.' });
    const read = await asked;
    expect(read.error).toBe(false);
    expect(read.text).toContain('dev-mac');
    expect(read.text).toContain('Connected.');
  });

  /* #2298: before the updater replaces a node's container, the node keeps the tail of that container's log in its volume.
     The orchestrator reads it through the node, by the node's id or by the name of its container. */
  it("reads a log a node kept of a container of its own an update replaced, by the container's name, and further back", async () => {
    const c = await company();
    const box = await c.machine(c.ceo, 'dev-mac');
    const call = await orchestrator(c);
    const name = `hornhoof-claude-${box.nodeId.slice(0, 8)}`;
    const kept = { at: '2026-11-30T19:00:00.000Z', container: `${name}-old-4242`, size: 5000 };

    const asked = call('logs', { node: name, saved: 1 });
    const ask = await askedOf(box.node, asked);
    expect(ask.saved).toEqual({ index: 1 });
    box.node.send({ type: 'node.log', requestId: ask.requestId, log: '', saved: { count: 2, log: { ...kept, from: 4000, text: 'Agent f7863b74 (claude): live words were not delivered: no turn is running.' } } });
    const read = await asked;
    expect(read.error).toBe(false);
    for (const said of ['dev-mac', `${name}-old-4242`, '1 of 2', '2026-11-30T19:00:00.000Z', 'no turn is running', 'before: 4000']) expect(read.text).toContain(said);

    const back = call('logs', { node: box.nodeId, saved: 1, before: 4000 });
    const again = await askedOf(box.node, back);
    expect(again.saved).toEqual({ index: 1, before: 4000 });
    box.node.send({ type: 'node.log', requestId: again.requestId, log: '', saved: { count: 2, log: { ...kept, from: 0, text: 'Node started at 2026-11-30T17:00:00.000Z.' } } });
    expect((await back).text).toContain('Node started at 2026-11-30T17:00:00.000Z.');
  });

  it('says so when the node keeps no such log, or runs a build that keeps none', async () => {
    const c = await company();
    const box = await c.machine(c.ceo, 'dev-mac');
    const call = await orchestrator(c);

    const none = call('logs', { node: box.nodeId, saved: 3 });
    const ask = await askedOf(box.node, none);
    box.node.send({ type: 'node.log', requestId: ask.requestId, log: '', saved: { count: 1, log: null } });
    expect(await none).toMatchObject({ error: true, text: expect.stringContaining('keeps 1') });

    const old = call('logs', { node: box.nodeId, saved: 1 });
    const asked = await askedOf(box.node, old);
    box.node.send({ type: 'node.log', requestId: asked.requestId, log: 'Node started at 2026-11-16T10:00:00.000Z.' });
    const answer = await old;
    expect(answer.error).toBe(true);
    expect(answer.text).toContain('older');
    expect(answer.text).not.toContain('Node started');
  });

  it('gives no log of a node this company does not have, and none to an employee whom the live log is not for', async () => {
    const c = await company();
    const box = await c.machine(c.ceo, 'dev-mac');
    const asks: { saved?: unknown }[] = [];
    box.node.ws.on('message', data => {
      const m = JSON.parse(String(data)) as { type: string; saved?: unknown };
      if (m.type === 'node.log.read') asks.push(m);
    });
    const call = await orchestrator(c);
    for (const node of [randomUUID(), 'hornhoof-claude-00000000', '../../etc']) expect((await call('logs', { node, saved: 1 })).error).toBe(true);
    const worker = (await c.turn(c.bruno)).call;
    const tried = await worker('logs', { node: box.nodeId, saved: 1 }).catch((err: unknown) => ({ error: true, text: String(err) }));
    expect(tried.error).toBe(true);

    /* The node hears its asks in order: the live log asked now is the first it hears of. */
    const live = call('logs', { node: box.nodeId });
    const ask = await nextOf(box.node, 'node.log.read');
    box.node.send({ type: 'node.log', requestId: ask.requestId, log: 'Connected.' });
    expect((await live).text).toContain('Connected.');
    expect(asks).toEqual([expect.not.objectContaining({ saved: expect.anything() })]);
  });
});
