import { and, eq, isNull } from 'drizzle-orm';
import type { FastifyInstance } from 'fastify';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { canViewAgent } from '../../auth/agent-view.js';
import { requireDepartmentChanger } from '../../auth/departments.js';
import { requirePerson, type Person } from '../../auth/session.js';
import type { Db } from '../../db/client.js';
import { agents, jobs, subscriptions } from '../../db/schema.js';
import { ApiError } from '../../errors.js';
import { cancelJob } from '../tasks/wake.js';
import { holdsMachine, installingMachines } from '../network/follow.js';
import { pickBuiltin } from '../nodes/builtin.js';
import { nodeIdentity, ownBuiltin, ownMachine, type NodeHub } from '../nodes/hub.js';
import { planNodes, type NodeRow } from '../nodes/nodes.js';
import { dispatchJob, TEST_PROMPT, TEST_TIMEOUT_MS } from './dispatch.js';
import { jobView, publicJob } from './views.js';

const IdParams = z.object({ id: z.uuid() });

/* A job of an agent goes with the agent; one of no agent, a plan's test say, with who started it and whose plan it is. */
async function mayRead(db: Db, me: Person, view: NonNullable<Awaited<ReturnType<typeof jobView>>>): Promise<boolean> {
  if (!view.agentId) return me.scopeKind === 'company' || view.createdBy === me.id || view.ownerId === me.id;
  return seesAgentOfJob(db, me, view.agentId);
}

async function seesAgentOfJob(db: Db, me: Person, agentId: string): Promise<boolean> {
  const [agent] = await db.select().from(agents).where(eq(agents.id, agentId));
  return Boolean(agent && (await canViewAgent(db, me, agent)));
}

const notOwner = () => new ApiError(403, 'forbidden', 'Only the owner can do this.', 'not_owner');
const offline = () => new ApiError(409, 'conflict', 'The machine for this subscription is offline. Start it and try again.', 'machine_offline');
/* Why none of a plan's machines that are online can run its test: none is signed in, or its program waits for the first
   setup its owner passes there. It names each node, what its check of the sign-in said and when, as the plan's card does
   (#2436); a node that has said nothing since this server started is not checked yet. */
function notReady(online: NodeRow[], hub: Pick<NodeHub, 'signInCheckedAt'>): ApiError {
  const checks = online.map(n => {
    const at = hub.signInCheckedAt(nodeIdentity(n.id));
    return { hostname: n.hostname, status: n.status, checkedAt: at === null ? null : new Date(at).toISOString() };
  });
  const said = checks.map(c => `${c.hostname}: ${c.status === 'needs_setup' ? 'signed in, its program waits for its first setup' : 'not signed in'}, ${c.checkedAt ? `checked at ${c.checkedAt}` : 'not checked yet since Hornhoof started'}`).join('; ');
  return online.some(n => n.status === 'needs_setup')
    ? new ApiError(409, 'conflict', `Finish the first setup of this subscription's program on its machine first (${said}).`, 'needs_setup', { nodes: checks })
    : new ApiError(409, 'conflict', `Sign in to this subscription on its machine first (${said}). Sign in with the button on the subscription's card, which signs in its program on that machine: a sign-in in a browser or in the app on a computer does not count.`, 'needs_login', { nodes: checks });
}

const updating = () => new ApiError(409, 'conflict', 'The machine for this subscription is installing a new build of Hornhoof. Try again in a few minutes.', 'machine_updating');

export function jobRoutes(app: FastifyInstance, ctx: Ctx): void {
  const { db, hub } = ctx;

  /* A tiny prompt that proves the whole path works: Hornhoof, the node, the sign-in, the provider. A plan's goes to one of
     its machines that is online and signed in. */
  app.post('/api/subscriptions/:id/test', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    /* A plan of another company is none here: its test would name that company's machines (#2436). */
    const [sub] = await db.select().from(subscriptions).where(and(eq(subscriptions.id, id), eq(subscriptions.companyId, me.companyId), isNull(subscriptions.removedAt)));
    if (!sub) throw new ApiError(404, 'not_found', 'This subscription does not exist.', 'subscription_unknown');
    if (sub.ownerPersonId !== me.id && me.scopeKind !== 'company') throw notOwner();
    const online = sub.kind === 'api_key' ? [] : (await planNodes(db, [sub.id])).filter(n => hub.isOnline(nodeIdentity(n.id)));
    /* An API key's check runs on a built-in node: the server's own as soon as it is connected, as the check is what
       makes its plan ready; else another machine's that is ready. */
    const builtinMachine = sub.kind !== 'api_key' ? null : hub.isOnline(ownBuiltin(ctx.config)) ? ownMachine(ctx.config) : await pickBuiltin(ctx, db, null);
    if (sub.kind === 'api_key' ? !builtinMachine : !online.length) throw offline();
    /* A machine that installs a build takes no check: one of the plan's other machines does, or the person hears why not. */
    const installing = await installingMachines(db, ctx.config);
    const ready = online.filter(n => n.status === 'ready');
    const node = ready.find(n => !installing.has(n.machineId));
    if (ready.length && !node) throw updating();
    if (sub.kind === 'personal' && !node) throw notReady(online, hub);

    const nodeId = node?.id ?? null;
    /* With the machine's row held, so the check and a word to install never cross. */
    const job = await db.transaction(async tx => {
      if (await holdsMachine(tx, nodeId)) return null;
      const [made] = await tx
        .insert(jobs)
        .values({ companyId: sub.companyId, subscriptionId: sub.id, nodeId, builtinMachine, prompt: TEST_PROMPT, timeoutMs: TEST_TIMEOUT_MS, createdBy: me.id })
        .returning({ id: jobs.id });
      return made!;
    });
    if (!job) throw updating();
    if (!(await dispatchJob(ctx, { id: job.id, subscriptionId: sub.id, nodeId, builtinMachine, prompt: TEST_PROMPT, sessionId: null, timeoutMs: TEST_TIMEOUT_MS, instructions: null, toolToken: null }))) {
      await db.update(jobs).set({ status: 'failed', error: 'machine_offline', finishedAt: new Date() }).where(eq(jobs.id, job.id));
      throw offline();
    }
    reply.code(201);
    return { job: publicJob((await jobView(db, job.id))!) };
  });

  app.get('/api/jobs/:id', async req => {
    const me = await requirePerson(req, db);
    const view = await jobView(db, IdParams.parse(req.params).id);
    if (!view || view.companyId !== me.companyId) throw new ApiError(404, 'not_found', 'This job does not exist.', 'job_unknown');
    if (!(await mayRead(db, me, view))) throw notOwner();
    return { job: publicJob(view) };
  });

  /* The whole company stops any running turn, a department's owner one of an employee of their department. */
  app.post('/api/jobs/:id/cancel', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id } = IdParams.parse(req.params);
    const [job] = await db
      .select({ status: jobs.status, agentId: jobs.agentId, departmentId: agents.departmentId })
      .from(jobs)
      .leftJoin(agents, eq(agents.id, jobs.agentId))
      .where(and(eq(jobs.id, id), eq(jobs.companyId, me.companyId)));
    await requireDepartmentChanger(db, me, job?.departmentId ?? null);
    if (job?.agentId && !(await seesAgentOfJob(db, me, job.agentId))) throw notOwner();
    if (!job) throw new ApiError(404, 'not_found', 'This job does not exist.', 'job_unknown');
    if (job.status !== 'running') throw new ApiError(409, 'conflict', 'This job is not running.', 'nothing_running');
    await cancelJob(ctx, id);
    return reply.code(202).send();
  });
}
