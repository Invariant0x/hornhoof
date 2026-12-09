import type { ServerMessage } from '@hornhoof/protocol';
import { and, asc, eq, inArray } from 'drizzle-orm';
import { onTestFinished } from 'vitest';
import { hashToken } from '../src/crypto/tokens.js';
import { agents, companies, departments, divisions, jobs, people, subscriptions, tasks } from '../src/db/schema.js';
import { createTask } from '../src/modules/tasks/engine.js';
import { connectNode, listen, mcp, setUpCompany, testApp, until } from './helpers.js';

const NODE_KEY = 'k'.repeat(40);

/* A company with the division Marketing, made of the departments Content and Video and run by its project manager, and
   Sales, a department in no division; each department has its head and one employee, all on the plan the built-in machine
   serves, so a letter to any of them goes out (#2470). */
export async function divisionsCompany() {
  const { app, db } = await testApp({ NODE_KEY });
  const url = await listen(app);
  const ceoToken = await setUpCompany(app);
  const builtin = await connectNode(url, NODE_KEY);
  onTestFinished(() => builtin.close());
  builtin.ws.on('message', data => {
    const message = JSON.parse(String(data)) as ServerMessage;
    if (message.type === 'agent.say') builtin.send({ type: 'agent.said', ref: message.ref, ok: true });
  });
  builtin.send({ type: 'hello', version: '0.3.0', loggedIn: true, running: [], terminals: true });
  /* The machine's hello ends the turns it does not run, so the turns the tests start come after it. */
  await until(() => app.ctx.hub.builtins().length > 0);
  const [acme] = await db.select().from(companies);
  const companyId = acme!.id;
  const [ceo] = await db.select().from(people);
  const [sub] = await db.select().from(subscriptions);
  const [orchestrator] = await db.select().from(agents).where(eq(agents.kind, 'orchestrator'));
  const [marketing] = await db.insert(divisions).values({ companyId, name: 'Marketing' }).returning();
  const [content, video, sales] = await db
    .insert(departments)
    .values([
      { companyId, templateKey: 'marketing', name: 'Content', roleCode: 'MKT', divisionId: marketing!.id, position: 1 },
      { companyId, templateKey: 'video_production', name: 'Video', roleCode: 'VID', divisionId: marketing!.id, position: 2 },
      { companyId, templateKey: 'sales', roleCode: 'SAL', position: 3 },
    ])
    .returning();
  const hire = async (name: string, kind: 'head' | 'worker', roleKey: string, departmentId: string) =>
    (await db.insert(agents).values({ companyId, kind, name, roleKey, departmentId, model: '', subscriptionId: sub!.id }).returning())[0]!;
  const [mira] = await db.insert(agents).values({ companyId, kind: 'manager', name: 'Mira', roleKey: 'DIV-PRJ', divisionId: marketing!.id, model: '', subscriptionId: sub!.id }).returning();
  const cora = await hire('Cora', 'head', 'MKT-HEAD', content!.id);
  const wen = await hire('Wen', 'worker', 'MKT-WRITE', content!.id);
  const vic = await hire('Vic', 'head', 'VID-HEAD', video!.id);
  const val = await hire('Val', 'worker', 'VID-EDIT', video!.id);
  const sara = await hire('Sara', 'head', 'SAL-HEAD', sales!.id);
  const sam = await hire('Sam', 'worker', 'SAL-OPS', sales!.id);
  let n = 0;
  /* Hornhoof's tools as a running turn of this agent sees them. */
  const tools = async (agent: { id: string }) => {
    const token = `tool-token-${++n}-0123456789abcdef0123456789`;
    await db.insert(jobs).values({ companyId, subscriptionId: sub!.id, agentId: agent.id, kind: 'conversation', prompt: 'hi', timeoutMs: 900000, status: 'running', startedAt: new Date(), toolTokenHash: hashToken(token) });
    return mcp(app, token);
  };
  /* A task the CEO gives a department, or a division's own level, held by whoever the test names: one of another department
     holds it as a checker of another department does. */
  const taskOf = async (place: { departmentId: string } | { divisionId: string }, holder: { id: string }, title = 'Work') => {
    const departmentId = 'departmentId' in place ? place.departmentId : null;
    const made = (await createTask(app.ctx, { personId: ceo!.id }, { title, brief: `${title}, in a line.`, body: '', departmentId, assigneeAgentId: holder.id })).task;
    const [row] = await db.update(tasks).set({ divisionId: 'divisionId' in place ? place.divisionId : null }).where(eq(tasks.id, made.id)).returning();
    return row!;
  };
  /* The turns an agent was woken for, oldest first: the built-in machine starts one at once. */
  const woken = async (agentId: string) =>
    db.select({ prompt: jobs.prompt, taskId: jobs.taskId }).from(jobs).where(and(eq(jobs.agentId, agentId), inArray(jobs.status, ['queued', 'running']))).orderBy(asc(jobs.createdAt));
  return {
    app, db, ctx: app.ctx, companyId, ceo: ceo!, ceoToken, orchestrator: orchestrator!,
    marketing: marketing!, content: content!, video: video!, sales: sales!,
    mira: mira!, cora, wen, vic, val, sara, sam,
    tools, taskOf, woken,
  };
}
