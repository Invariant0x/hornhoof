/* What an agent kept in its node's /tmp, its scratchpad too, is gone once the node runs in a new container, as after an
   update that replaced it (#2295, 4). Its first turn on that node since says so, once; a node that came back in the same
   container says nothing. Made-up machines and people. */
import { eq } from 'drizzle-orm';
import { describe, expect, it, onTestFinished } from 'vitest';
import { agents, jobs } from '../src/db/schema.js';
import { scratchGone } from '../src/modules/conversation/scratch-gone.js';
import { nodeIdentity } from '../src/modules/nodes/hub.js';
import { wakeAll } from '../src/modules/tasks/wake.js';
import { connectNode, nextOf, until, type FakeNode } from './helpers.js';
import { company, idle } from './test-runs-company.js';

const GONE = /what you kept in its \/tmp, your scratchpad too, is gone/;

/* Bruno works on #1 on his plan's machine, whose node said how it came up; he had a turn there ten minutes ago. */
async function stand() {
  const c = await company();
  const mac = await c.machine(c.ceo, 'dev-mac');
  await c.db.update(agents).set({ subscriptionId: mac.subscriptionId }).where(eq(agents.id, c.bruno.id));
  let node: FakeNode = mac.node;
  /* The node starts again in this container and greets Hornhoof, running nothing. */
  const comesUp = async (container: string) => {
    node.close();
    await until(() => !c.app.ctx.hub.isOnline(nodeIdentity(mac.nodeId)));
    node = await connectNode(c.url, mac.key);
    onTestFinished(() => node.close());
    node.send({ type: 'hello', version: '0.5.0', loggedIn: true, running: [], load: idle(), tests: [], work: true, boot: { startedAt: new Date().toISOString(), machineUpAt: '2026-11-30T08:00:00.000Z', container } });
    await until(() => c.app.ctx.hub.isReady(nodeIdentity(mac.nodeId)));
  };
  await comesUp('c0ffee000001');
  const before = new Date(Date.now() - 10 * 60_000);
  /* A turn of Bruno's there that went out at this time with these words and is over. */
  const ran = (at: Date, prompt: string) => c.db.insert(jobs).values({ companyId: c.task.companyId, subscriptionId: mac.subscriptionId, nodeId: mac.nodeId, agentId: c.bruno.id, taskId: c.task.id, kind: 'conversation', prompt, timeoutMs: 900000, status: 'done', createdAt: at, startedAt: at, finishedAt: new Date(at.getTime() + 60_000) });
  await ran(before, 'Work on #1');
  /* Bruno's next turn on #1 goes out to the node. */
  const nextTurn = async () => {
    await wakeAll(c.app.ctx, [{ agentId: c.bruno.id, taskId: c.task.id, why: 'assigned' }]);
    return nextOf(node, 'job.run');
  };
  /* What a turn of Bruno's that went out to the node now would be told. */
  const toldNext = () => scratchGone(c.db, c.bruno.id, mac.nodeId);
  return { comesUp, nextTurn, toldNext, ranNow: (prompt: string) => ran(new Date(), prompt) };
}

describe('files an agent kept in its node’s /tmp', () => {
  it('are said to be gone in its first turn on that node once the node runs in a new container, and only then', async () => {
    const s = await stand();
    await s.comesUp('c0ffee000002');
    const first = await s.nextTurn();
    expect(first.prompt).toMatch(GONE);
    expect(first.prompt).toMatch(/dev-mac runs in a new container since/);
    expect(await s.toldNext()).toBeNull();
  });

  it('are still said to be gone after a first turn there that went out with no words, as one that only starts the program', async () => {
    const s = await stand();
    await s.comesUp('c0ffee000002');
    await s.ranNow('');
    const next = await s.nextTurn();
    expect(next.prompt).toMatch(GONE);
    expect(await s.toldNext()).toBeNull();
  });

  it('are not said to be gone when the node came back in the same container', async () => {
    const s = await stand();
    await s.comesUp('c0ffee000001');
    expect((await s.nextTurn()).prompt).not.toMatch(GONE);
  });
});
