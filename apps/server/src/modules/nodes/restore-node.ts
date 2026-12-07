import { and, arrayContains, eq, gt, isNull, or } from 'drizzle-orm';
import type { FastifyInstance } from 'fastify';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { requirePerson, type Person } from '../../auth/session.js';
import type { Db } from '../../db/client.js';
import { machines, nodeCodes, nodes, subscriptions } from '../../db/schema.js';
import { ApiError } from '../../errors.js';
import { idOnly } from '../../db/selections.js';
import { createNodeCode, lockCommandOwner } from './codes.js';
import { commandFor } from './command.js';
import { nodeIdentity } from './hub.js';
import { settlePlans, shownMachine } from './nodes.js';

const RestoreParams = z.object({ id: z.uuid(), subscription: z.uuid() }).strict();

const notOwner = (what: string) => new ApiError(403, 'forbidden', `Only the owner of this ${what} can do this.`, 'not_owner');
const nodeUnknown = () => new ApiError(404, 'not_found', 'This plan has no node on this machine. Add the plan to the machine instead.', 'node_unknown');
const nodeConnected = () => new ApiError(409, 'conflict', 'This node is connected. Nothing to install again.', 'node_connected');

/* The machine and the personal plan, both the caller's own: a head acting for them may not, the orchestrator may. */
async function ownPair(db: Db, config: Ctx['config'], me: Person, machineId: string, planId: string) {
  if (me.viaHead) throw notOwner('machine');
  const [machine] = await db.select().from(machines).where(and(eq(machines.id, machineId), isNull(machines.revokedAt), shownMachine(config)));
  if (!machine) throw new ApiError(404, 'not_found', 'This machine does not exist.', 'machine_unknown');
  if (machine.personId !== me.id) throw notOwner('machine');
  const [plan] = await db.select().from(subscriptions).where(and(eq(subscriptions.id, planId), eq(subscriptions.kind, 'personal'), isNull(subscriptions.removedAt)));
  if (!plan) throw new ApiError(404, 'not_found', 'This subscription does not exist.', 'subscription_unknown');
  if (plan.ownerPersonId !== me.id) throw notOwner('subscription');
  return { machine, plan };
}

/* A command given before to install this plan on this machine ends: only the newest one works. So does one for the plan
   that names no machine: such a command takes only a plan with no node that has a key, and the press may end the plan's
   last key, which would bring it alive on any computer it is run on. */
async function endEarlierCommands(tx: Db, personId: string, machineId: string, planId: string): Promise<void> {
  await tx.update(nodeCodes).set({ commandEnc: null, usedAt: new Date() }).where(and(
    eq(nodeCodes.personId, personId), or(eq(nodeCodes.machineId, machineId), isNull(nodeCodes.machineId)), eq(nodeCodes.core, false),
    arrayContains(nodeCodes.subscriptionIds, [planId]), isNull(nodeCodes.usedAt), gt(nodeCodes.expiresAt, new Date()),
  ));
}

/* The owner installs a plan's node again on one machine of theirs after its install there was lost (#2403). The node's row
   stays with its id, its machine's departments and the agents on it; its old key stops working at once, so the lost
   install can never come back with it; and a command for this machine alone installs the node again, whose join takes the
   same row back with a new key. A connected node is refused. Each press gives a new command and ends the one before, so a
   command that expired or an install that failed is simply pressed again. The plan's nodes on other machines and the
   other nodes of this machine are left as they are. */
export function restoreNodeRoutes(app: FastifyInstance, ctx: Ctx): void {
  const { db, config, hub } = ctx;
  app.post('/api/machines/:id/plans/:subscription/restore', async (req, reply) => {
    const me = await requirePerson(req, db);
    const { id, subscription } = RestoreParams.parse(req.params);
    const { machine, plan } = await ownPair(db, config, me, id, subscription);
    const made = await db.transaction(async tx => {
      await lockCommandOwner(tx, me.id);
      /* In the join's order, the commands, then the plan, then its node, so a press and the join of a command before it
         wait for each other and never lock each other out. */
      await endEarlierCommands(tx, me.id, machine.id, plan.id);
      await tx.select(idOnly(subscriptions)).from(subscriptions).where(eq(subscriptions.id, plan.id)).for('update');
      const [node] = await tx.select({ id: nodes.id }).from(nodes).where(and(eq(nodes.machineId, machine.id), eq(nodes.subscriptionId, plan.id))).for('update');
      if (!node) throw nodeUnknown();
      if (hub.isOnline(nodeIdentity(node.id))) throw nodeConnected();
      await tx.update(nodes).set({ keyHash: null, status: 'needs_login' }).where(eq(nodes.id, node.id));
      /* The plan's state follows its nodes, as wherever a key ends: with no other node signed in it waits for a machine. */
      await settlePlans(tx, [plan.id]);
      const code = await createNodeCode(tx, { companyId: me.companyId, personId: me.id, subscriptionIds: [plan.id], machineId: machine.id });
      return commandFor(tx, config, me, code);
    });
    reply.code(201);
    return made;
  });
}
