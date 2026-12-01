import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { jobs, tasks } from '../src/db/schema.js';
import { enqueueTurn } from '../src/modules/conversation/queue.js';
import { handleNodeMessage } from '../src/modules/nodes/messages.js';
import { createRoute, routeOf, routeSnapshot } from '../src/modules/tasks/echelons-store.js';
import { mapOf, turnAlarms } from '../src/modules/tasks/program-state.js';
import { reconcile } from '../src/modules/tasks/reconcile.js';
import { taskWakeOf } from '../src/modules/tasks/wake-state.js';
import { BUILTIN } from './builtin.js';
import { failureCompany } from './failure-company.js';
import { developmentStages } from './templates-once.js';

/* #2300: a turn of Hornhoof whose words never went into its agent's program, as when it waits on the node behind work of
   the program no turn was opened for (#2293), is called off once that program gave no sign of life for a while, and its
   words go again in the same session, at most twice; then Operations hears of it once. The node says whether the words
   went in. The clock is the test's: each check is given its time, which starts an hour back so that every turn may go out
   at once. */
const MIN = 60_000;
/* How long a turn whose words did not go in waits with no sign of life of its program before Hornhoof calls it off: past
   the node's own restart of such a program after 3 minutes (#2293). */
const QUIET = 5 * MIN;
const WORDS = 'Build the checkout page.';

type Company = Awaited<ReturnType<typeof failureCompany>>;

/* A working task with its required route, and the turn its wake sent out. */
async function atWork() {
  const c = await failureCompany();
  const [task] = await c.db.insert(tasks).values({ companyId: c.companyId, number: 1, title: 'Checkout', status: 'working', assigneeAgentId: c.agent.id }).returning();
  await c.db.transaction(tx => createRoute(tx, task!, {}, developmentStages()));
  const taskWake = taskWakeOf(task!, { why: 'go_on' }, routeSnapshot(await routeOf(c.db, task!), task!.assigneeAgentId));
  const id = await enqueueTurn(c.ctx, { companyId: c.companyId, agentId: c.agent.id, taskId: task!.id, prompt: WORDS, createdBy: null, message: { personId: null, text: WORDS, taskWake } });
  return { ...c, task: task!, id, t0: Date.now() - 60 * MIN };
}

/* What the node tells of the program: whether the turn's words went in, when the program last gave a sign of life, here
   at work it took up before this turn, and its state, thinking unless said. */
type Told = { entered?: boolean; signAt: number; state?: 'thinking' | 'tool' | 'asking' };

/* The turn went out at the given time, and its node tells what its program does then. */
async function waits(c: Company, id: string, at: number, told: Told) {
  await c.db.update(jobs).set({ startedAt: new Date(at) }).where(eq(jobs.id, id));
  await tells(c, id, at, told);
}
const tells = (c: Company, id: string, at: number, { entered, signAt, state = 'thinking' }: Told) =>
  handleNodeMessage(c.ctx, BUILTIN, { type: 'job.program', jobId: id, state, since: at, screenAt: at, signAt, ...(entered === undefined ? {} : { entered }) }, new Date(at));

const calledOff = (c: Company, id: string) => c.sent.mock.calls.some(([, m]) => m.type === 'job.cancel' && m.jobId === id);
const againOf = async (c: Company, id: string) => (await c.turnsOf()).filter(j => j.continueOf === id);
/* The node tells the end of a turn Hornhoof called off. */
const ended = (c: Company, id: string, at: number) =>
  handleNodeMessage(c.ctx, BUILTIN, { type: 'job.done', jobId: id, ok: false, sessionId: 'session', result: 'Stopped.', tail: '', error: 'cancelled' }, new Date(at));

describe('a turn whose words never went into its program', () => {
  it('is called off once its program gave no sign of life for 5 minutes, and its words go again in the same session', async () => {
    const c = await atWork();
    await waits(c, c.id, c.t0, { entered: false, signAt: c.t0 - 30 * MIN });

    await reconcile(c.ctx, new Date(c.t0 + QUIET - 1_000));
    expect(calledOff(c, c.id), 'not before 5 minutes').toBe(false);
    expect(await againOf(c, c.id)).toEqual([]);

    await reconcile(c.ctx, new Date(c.t0 + QUIET));
    expect(calledOff(c, c.id), 'the node stops the turn').toBe(true);
    const [again, ...more] = await againOf(c, c.id);
    expect(more).toEqual([]);
    expect(again!.prompt).toContain(WORDS);
    expect(again!.prompt).toMatch(/retry 1 of 2/);
    expect(await c.turnsOf(c.watcher.id), 'Operations hears nothing yet').toEqual([]);
    expect(await c.turnsOf(c.head.id), 'nor the head, of a silent program').toEqual([]);

    await ended(c, c.id, c.t0 + QUIET);
    expect(await c.jobOf(again!.id), 'the retry goes out once the turn ended').toMatchObject({ status: 'running', sessionId: 'session' });
  });

  it('after 2 retries that went the same way, runs no third and tells Operations once: who, on which node, since when', async () => {
    const c = await atWork();
    let id = c.id;
    let at = c.t0;
    for (const attempt of [1, 2]) {
      await waits(c, id, at, { entered: false, signAt: c.t0 - 30 * MIN });
      await reconcile(c.ctx, new Date(at + QUIET));
      await ended(c, id, at + QUIET);
      const [again] = await againOf(c, id);
      expect(again?.prompt, `retry ${attempt}`).toMatch(new RegExp(`retry ${attempt} of 2`));
      id = again!.id;
      at += QUIET + MIN;
    }
    await waits(c, id, at, { entered: false, signAt: c.t0 - 30 * MIN });
    await reconcile(c.ctx, new Date(at + QUIET));
    await reconcile(c.ctx, new Date(at + 3 * QUIET));

    expect(calledOff(c, id), 'the last turn waits on').toBe(false);
    expect(await againOf(c, id), 'no third retry').toEqual([]);
    const told = await c.turnsOf(c.watcher.id);
    expect(told, 'one message to Operations').toHaveLength(1);
    expect(told[0]!.prompt).toContain(c.agent.name);
    expect(told[0]!.prompt).toContain(id);
    expect(told[0]!.prompt).toContain('built-in node');
    expect(told[0]!.prompt).toContain(new Date(at).toISOString());
    expect(told[0]!.prompt).toMatch(/2 retries/);
    expect(await c.turnsOf(c.head.id), 'no alarm of a silent program besides').toEqual([]);
  });

  it('is left alone while its program gives signs of life, however long it waits', async () => {
    const c = await atWork();
    await waits(c, c.id, c.t0, { entered: false, signAt: c.t0 - 30 * MIN });
    for (let at = c.t0 + MIN; at <= c.t0 + 3 * QUIET; at += MIN) {
      await tells(c, c.id, at, { entered: false, signAt: at - 30_000 });
      await reconcile(c.ctx, new Date(at));
    }
    expect(calledOff(c, c.id)).toBe(false);
    expect(await againOf(c, c.id)).toEqual([]);
  });
});

describe('a turn this net leaves alone', () => {
  it('whose words went into its program, however quiet the program is', async () => {
    const c = await atWork();
    await waits(c, c.id, c.t0, { entered: true, signAt: c.t0 });
    await reconcile(c.ctx, new Date(c.t0 + 3 * QUIET));
    expect(calledOff(c, c.id)).toBe(false);
    expect(await againOf(c, c.id)).toEqual([]);
  });

  /* A tool may run long and quiet, and a person may take long to answer: the node does not restart such a program either. */
  it.each(['tool', 'asking'] as const)('whose program is at work in a call (%s), however quiet', async state => {
    const c = await atWork();
    await waits(c, c.id, c.t0, { entered: false, signAt: c.t0 - 30 * MIN, state });
    await tells(c, c.id, c.t0 + 3 * QUIET, { entered: false, signAt: c.t0 - 30 * MIN, state });
    await reconcile(c.ctx, new Date(c.t0 + 3 * QUIET));
    expect(calledOff(c, c.id)).toBe(false);
    expect(await againOf(c, c.id)).toEqual([]);
  });

  it('whose program is at a quiet tool: the silent watch still tells of it', async () => {
    const c = await atWork();
    await waits(c, c.id, c.t0, { entered: false, signAt: c.t0 - 30 * MIN, state: 'tool' });
    await tells(c, c.id, c.t0 + 3 * QUIET, { entered: false, signAt: c.t0 - 30 * MIN, state: 'tool' });
    await reconcile(c.ctx, new Date(c.t0 + 3 * QUIET));
    expect(mapOf(turnAlarms, c.ctx).get(c.id)).toMatchObject({ reason: 'program_stalled' });
  });

  it('of a node that does not say whether its words went in', async () => {
    const c = await atWork();
    await waits(c, c.id, c.t0, { signAt: c.t0 - 30 * MIN });
    await reconcile(c.ctx, new Date(c.t0 + 3 * QUIET));
    expect(calledOff(c, c.id)).toBe(false);
    expect(await againOf(c, c.id)).toEqual([]);
  });
});
