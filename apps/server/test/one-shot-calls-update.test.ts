/* One-shot calls and a machine that updates (#2295, 3): a call that cannot go out as its machine updates waits for it and
   goes once it is back, up to a limit, instead of ending at once as if no machine were online. A call of a turn that still
   runs on a machine that waits for its update goes in, as that turn holds the wait anyway. Made-up machines and people. */
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { ServerMessage } from '@hornhoof/protocol';
import { and, eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { hashToken } from '../src/crypto/tokens.js';
import { departments, jobs, nodes, oneShotCalls } from '../src/db/schema.js';
import { sendWaitingCalls } from '../src/modules/calls/calls.js';
import { nodeIdentity } from '../src/modules/nodes/hub.js';
import { connectNode, mcp, nextOf, until, type FakeNode } from './helpers.js';
import { ownDatabases } from './helpers-db.js';
import { company, idle } from './test-runs-company.js';

ownDatabases();

type JobRun = Extract<ServerMessage, { type: 'job.run' }>;

/* A company with Bruno's turn running on #1 on his plan's machine, its tools, and the machine's updater asking to update. */
async function stand() {
  const c = await company({ HORNHOOF_CONTROL_DIR: mkdtempSync(join(tmpdir(), 'hh-calls-update-')) });
  const mac = await c.machine(c.ceo, 'dev-mac');
  const token = 'tool-token-calls-update-0123456789abcdef';
  const [turn] = await c.db.insert(jobs).values({ companyId: c.task.companyId, subscriptionId: mac.subscriptionId, nodeId: mac.nodeId, agentId: c.bruno.id, taskId: c.task.id, kind: 'conversation', prompt: 'go', timeoutMs: 900000, status: 'running', startedAt: new Date(), toolTokenHash: hashToken(token) }).returning();
  const client = await mcp(c.app, token);
  const call = async (name: string, args: Record<string, unknown> = {}) => {
    const res = (await client.callTool({ name, arguments: args })) as { content: { text: string }[]; isError?: boolean };
    return { text: res.content[0]!.text, error: res.isError === true };
  };
  const ask = async () => (await c.app.inject({ method: 'POST', url: '/api/nodes/update', headers: { authorization: `Bearer ${mac.key}` }, payload: {} })).json();
  const callJobs = async (judge: boolean) =>
    (await c.db.select({ job: jobs }).from(oneShotCalls).innerJoin(jobs, eq(jobs.id, oneShotCalls.jobId)).where(and(eq(oneShotCalls.taskId, c.task.id), eq(oneShotCalls.judge, judge)))).map(r => r.job);
  return { c, mac, turn: turn!, call, ask, callJobs };
}

/* The node runs a call and answers. */
function answer(node: FakeNode, run: JobRun, result: string) {
  node.send({ type: 'job.done', jobId: run.jobId, ok: true, sessionId: null, result, tail: '', error: null });
}

/* A batch with a judge whose one call runs on the machine; the turn that started it ended, and the machine waits for its
   update, held by that call. The machine's last report, just before the call, counted no job, as a node counts a job only
   in its next report, twenty seconds on: the call holds the update all the same (#2295). Once the call answers, its judge
   is due while the machine waits. */
async function judgeDue(s: Awaited<ReturnType<typeof stand>>) {
  s.mac.node.send({ type: 'load', ...idle() });
  await s.call('start_calls', { brief: 'Check the links.', judge: 'Keep only the broken links that are real.' });
  const run = await nextOf(s.mac.node, 'job.run');
  s.mac.node.send({ type: 'job.started', jobId: run.jobId });
  await until(async () => (await s.callJobs(false))[0]?.status === 'running');
  await s.c.db.update(jobs).set({ status: 'done', finishedAt: new Date() }).where(eq(jobs.id, s.turn.id));
  expect(await s.ask()).toMatchObject({ ready: false, drain: { state: 'waiting' } });
  answer(s.mac.node, run, 'The link to the shop is broken.');
  await until(async () => (await s.callJobs(true)).length === 1);
  return (await s.callJobs(true))[0]!;
}

/* Bruno's turn runs on another machine of his plan, and the plan's machine the calls go to restarts for its update. */
async function restarting(s: Awaited<ReturnType<typeof stand>>) {
  await s.c.db.update(jobs).set({ nodeId: null }).where(eq(jobs.id, s.turn.id));
  expect(await s.ask()).toMatchObject({ ready: true, drain: { state: 'restarting' } });
}

/* The machine restarts in a new container and greets Hornhoof again. */
async function backFromUpdate(s: Awaited<ReturnType<typeof stand>>) {
  s.mac.node.close();
  await until(() => !s.c.app.ctx.hub.isOnline(nodeIdentity(s.mac.nodeId)));
  const back = await connectNode(s.c.url, s.mac.key);
  onTestFinished(() => back.close());
  back.send({ type: 'hello', version: '0.5.0', loggedIn: true, running: [], load: idle(), tests: [], work: true, boot: { startedAt: new Date().toISOString(), machineUpAt: '2026-11-30T08:00:00.000Z', container: 'node-dev-mac' } });
  return back;
}

/* What the server tells nodes of one job, in order, whether it reached a node or not. beforeRun: what happens as the job is
   about to go out, before it does; cancel tells its node to drop it there and then. */
function toldOf(s: Awaited<ReturnType<typeof stand>>, jobId: string, beforeRun: (cancel: () => void) => void): string[] {
  const hub = s.c.app.ctx.hub;
  const real = hub.send.bind(hub);
  const told: string[] = [];
  const spy = vi.spyOn(hub, 'send').mockImplementation((node, msg, written) => {
    if (!('jobId' in msg) || msg.jobId !== jobId) return real(node, msg, written);
    if (msg.type === 'job.run') beforeRun(() => { told.push('job.cancel'); real(node, { type: 'job.cancel', jobId }); });
    told.push(msg.type);
    return real(node, msg, written);
  });
  onTestFinished(() => { spy.mockRestore(); });
  return told;
}

/* Whatever the server does on the node's hello has ended: it handles a node's words in order, and this next one it shows. */
async function helloHandled(s: Awaited<ReturnType<typeof stand>>, back: FakeNode) {
  back.send({ type: 'status', loggedIn: false, limits: null });
  await until(async () => (await s.c.db.select({ status: nodes.status }).from(nodes).where(eq(nodes.id, s.mac.nodeId)))[0]?.status === 'needs_login');
}

describe('one-shot calls and a machine that updates', () => {
  it('go in to a machine that waits for its update while the turn that started them runs there', async () => {
    const s = await stand();
    expect(await s.ask()).toMatchObject({ ready: false, drain: { state: 'waiting', turnsLeft: 1 } });
    expect(await s.call('start_calls', { brief: 'Count the words.' })).toMatchObject({ error: false });
    expect(await s.callJobs(false)).toEqual([expect.objectContaining({ status: 'queued', error: null })]);
    expect(await nextOf(s.mac.node, 'job.run')).toMatchObject({ call: true, prompt: expect.stringContaining('Count the words.') });
  });

  it('wait for a machine that restarts for its update, and go to it once it is back', async () => {
    const s = await stand();
    const judge = await judgeDue(s);
    expect(judge).toMatchObject({ status: 'queued', error: null });
    expect(await s.ask()).toMatchObject({ ready: true, drain: { state: 'restarting' } });
    s.mac.node.close();
    await until(() => !s.c.app.ctx.hub.isOnline(nodeIdentity(s.mac.nodeId)));
    expect(await s.callJobs(true)).toEqual([expect.objectContaining({ status: 'queued', error: null })]);
    const back = await connectNode(s.c.url, s.mac.key);
    onTestFinished(() => back.close());
    back.send({ type: 'hello', version: '0.5.0', loggedIn: true, running: [], load: idle(), tests: [], work: true, boot: { startedAt: new Date().toISOString(), machineUpAt: '2026-11-30T08:00:00.000Z', container: 'node-dev-mac' } });
    const run = await nextOf(back, 'job.run');
    expect(run).toMatchObject({ jobId: judge.id, call: true, prompt: expect.stringContaining('Keep only the broken links that are real.') });
    expect(await s.callJobs(true)).toEqual([expect.objectContaining({ status: 'queued', error: null })]);
    answer(back, run, 'The link to the shop is broken.\nVERDICT: {"pass": false, "reason": "one link is broken"}');
    await until(async () => (await s.c.wokeWith(s.c.bruno.id)) !== null);
    expect(await s.c.wokeWith(s.c.bruno.id)).toMatch(/The judge's verdict: did not pass: one link is broken\./);
  });

  it("go out, once their machine is back, with a fresh clone of the branch they named, of the task's repository", async () => {
    const s = await stand();
    await restarting(s);
    expect(await s.call('start_calls', { brief: 'Read the README and list what is missing.', branch: 'task-1' })).toMatchObject({ error: false, text: expect.stringContaining("Your plan's machine is updating") });
    expect(await s.callJobs(false)).toEqual([expect.objectContaining({ status: 'queued', error: null, waitsForMachine: expect.any(Date) })]);
    const back = await backFromUpdate(s);
    const run = await nextOf(back, 'job.run');
    expect(run).toMatchObject({ call: true, workspace: { repo: { url: 'https://github.com/acme/shop.git', branch: 'task-1' } } });
    expect(run.prompt).toContain('a fresh clone of https://github.com/acme/shop.git at branch task-1');
  });

  it('go out, once their machine is back, still only reading the branch they were started to read (#2332)', async () => {
    const s = await stand();
    await restarting(s);
    expect(await s.call('start_calls', { brief: 'Read the diff and list what it breaks.', branch: 'task-1', read: true })).toMatchObject({ error: false });
    expect(await s.callJobs(false)).toEqual([expect.objectContaining({ status: 'queued', waitsForMachine: expect.any(Date) })]);
    const back = await backFromUpdate(s);
    const run = await nextOf(back, 'job.run');
    expect(run).toMatchObject({ call: true, workspace: { repo: { branch: 'task-1' }, read: true } });
    expect(run.prompt).toContain('Install nothing: this call reads the code and the diff only.');
  });

  it('go out, once their machine is back, with a clone to work in when they were not started to read', async () => {
    const s = await stand();
    await restarting(s);
    expect(await s.call('start_calls', { brief: 'Fix the README.', branch: 'task-1' })).toMatchObject({ error: false });
    const back = await backFromUpdate(s);
    const run = await nextOf(back, 'job.run');
    expect(run.workspace).toMatchObject({ repo: { branch: 'task-1' } });
    expect(run.workspace).not.toHaveProperty('read');
  });

  it("go out, once their machine is back, with a clone to work in, though their input quotes a reading call's own words", async () => {
    const s = await stand();
    await s.call('start_calls', { brief: 'Read the diff and list what it breaks.', branch: 'task-1', read: true });
    const reading = await nextOf(s.mac.node, 'job.run');
    expect(reading.workspace).toMatchObject({ read: true });
    answer(s.mac.node, reading, 'The link to the shop is broken.');
    await until(async () => (await s.callJobs(false))[0]?.status === 'done');
    await restarting(s);
    /* The worker that fixes it is handed the reading worker's prompt, which tells of a reading clone. */
    expect(await s.call('start_calls', { brief: 'Fix what the reading worker found and push it to a branch of your own.', branch: 'task-1', inputs: [reading.prompt] })).toMatchObject({ error: false });
    expect((await s.callJobs(false)).filter(job => job.waitsForMachine !== null)).toHaveLength(1);
    const back = await backFromUpdate(s);
    const run = await nextOf(back, 'job.run');
    expect(run.prompt).toContain("> The clone may hold only the folders the branch changed against the repository's default branch.");
    expect(run.prompt).toContain('Install nothing: this call reads the code and the diff only.');
    expect(run.workspace).toMatchObject({ repo: { branch: 'task-1' } });
    expect(run.workspace).not.toHaveProperty('read');
  });

  it('are dropped by their node when a stop comes as they go out after the wait, its word to the node before them', async () => {
    const s = await stand();
    await restarting(s);
    await s.call('start_calls', { brief: 'Count the words.' });
    const [waiting] = await s.callJobs(false);
    /* The stop is written as the call leaves its wait, and its word reaches the node before the call does. */
    const told = toldOf(s, waiting!.id, cancel => {
      cancel();
      void s.c.db.update(jobs).set({ status: 'failed', error: 'cancelled', result: 'Stopped.', finishedAt: new Date() }).where(eq(jobs.id, waiting!.id)).then(() => undefined);
    });
    await helloHandled(s, await backFromUpdate(s));
    expect(told).toEqual(['job.cancel', 'job.run', 'job.cancel']);
  });

  it('tell the node to drop a waiting call only once its stop is written', async () => {
    const s = await stand();
    await restarting(s);
    const started = await s.call('start_calls', { brief: 'Count the words.' });
    const batch = /batch ([0-9a-f-]{36})/.exec(started.text)![1]!;
    const [waiting] = await s.callJobs(false);
    const seen: (string | undefined)[] = [];
    const hub = s.c.app.ctx.hub;
    const real = hub.send.bind(hub);
    const spy = vi.spyOn(hub, 'send').mockImplementation((node, msg, written) => {
      if (msg.type === 'job.cancel' && msg.jobId === waiting!.id) void s.c.db.select({ status: jobs.status }).from(jobs).where(eq(jobs.id, waiting!.id)).then(([row]) => seen.push(row?.status));
      return real(node, msg, written);
    });
    onTestFinished(() => { spy.mockRestore(); });
    expect(await s.call('stop_calls', { batch })).toMatchObject({ error: false });
    await until(() => seen.length === 1);
    expect(seen).toEqual(['failed']);
  });

  it("end, saying so, when the task's repository was taken away while they waited", async () => {
    const s = await stand();
    await restarting(s);
    expect(await s.call('start_calls', { brief: 'Read the README and list what is missing.', branch: 'task-1' })).toMatchObject({ error: false });
    await s.c.db.update(departments).set({ repoUrl: null }).where(eq(departments.companyId, s.c.task.companyId));
    await backFromUpdate(s);
    await until(async () => (await s.callJobs(false))[0]?.status === 'failed');
    expect(await s.callJobs(false)).toEqual([expect.objectContaining({ status: 'failed', error: 'machine_offline', tail: "Its task's repository, to clone task-1 from, is not set any more." })]);
  });

  it('end, saying how long they waited, when their machine is not back from its update within the limit', async () => {
    const s = await stand();
    const judge = await judgeDue(s);
    expect(judge).toMatchObject({ status: 'queued', error: null });
    expect(await s.ask()).toMatchObject({ ready: true, drain: { state: 'restarting' } });
    s.mac.node.close();
    await until(() => !s.c.app.ctx.hub.isOnline(nodeIdentity(s.mac.nodeId)));
    vi.useFakeTimers({ toFake: ['Date'] });
    onTestFinished(() => { vi.useRealTimers(); });
    vi.setSystemTime(Date.now() + 54 * 60_000);
    await sendWaitingCalls(s.c.app.ctx);
    expect(await s.callJobs(true)).toEqual([expect.objectContaining({ status: 'queued', error: null })]);
    vi.setSystemTime(Date.now() + 2 * 60_000);
    await sendWaitingCalls(s.c.app.ctx);
    expect(await s.callJobs(true)).toEqual([expect.objectContaining({ status: 'failed', error: 'machine_offline', tail: expect.stringMatching(/^It waited 55 min for the machine of your plan to come back from its update\./) })]);
    await until(async () => (await s.c.wokeWith(s.c.bruno.id)) !== null);
    expect(await s.c.wokeWith(s.c.bruno.id)).toMatch(/The judge failed \(machine_offline\)\.[\s\S]*It waited 55 min for the machine of your plan/);
  });
});
