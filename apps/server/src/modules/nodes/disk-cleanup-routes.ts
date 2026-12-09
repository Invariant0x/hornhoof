import { CLEANUP_LIST_MAX, DISK_CLEANUP_AREAS } from '@hornhoof/protocol';
import type { FastifyInstance } from 'fastify';
import { z } from 'zod';
import type { Ctx } from '../../app.js';
import { requirePerson } from '../../auth/session.js';
import { ApiError } from '../../errors.js';
import { chosenOf, cleanMachine, hasOnlinePreviewNode, peekPreview, planMachine, takePreview } from './disk-cleanup.js';
import type { NodeIdentity } from './hub.js';

type Person = Awaited<ReturnType<typeof requirePerson>>;

/* Who may have a machine's disk cleaned, as its budget is set (#2374): the machine as the person may change it, and its nodes
   on the line, once the person has the right to clean it: the one who joined the computer, by themselves or through the
   orchestrator; not a head, not the CEO of a computer that is not theirs, never the server's own computer. */
export type CleanupRight<M extends { id: string }> = {
  machine(me: Person, id: string): Promise<M>;
  nodes(me: Person, machine: M): Promise<NodeIdentity[]>;
};

const IdParams = z.object({ id: z.uuid() });
/* The plan the owner saw, by when the server made it, and the folders of agents in it with work on no remote that the owner
   chose to let go, by their ids in it (#2489): without them none of those goes. */
const CleanBody = z.object({ previewAt: z.iso.datetime(), unsaved: z.array(z.string().min(1).max(700)).max(CLEANUP_LIST_MAX).optional() }).strict();

const offline = () => new ApiError(409, 'conflict', 'No node of this machine answered now, so its disk cannot be cleaned. Try again once it is on the line.', 'machine_offline');
const stale = () => new ApiError(409, 'conflict', 'This is not the last plan of a cleaning of this machine, or it was carried out already: look at a new plan first.');

/* The areas of a node's folders the person may have cleaned, as the right stands when the cleaning is asked for: each node
   checks again, before each object, that its area is among them. The right to clean a machine is all of its areas. */
const areasNow = () => [...DISK_CLEANUP_AREAS];

/* A cleaning of a machine's disk at its owner's word (#2393): first the plan, the objects that would go and the bytes that
   would come back, then the cleaning of that plan, with what went, the bytes that came back and what stayed and why. */
export function diskCleanupRoutes<M extends { id: string }>(app: FastifyInstance, ctx: Ctx, right: CleanupRight<M>): void {
  app.post('/api/machines/:id/disk-cleanup/preview', async req => {
    const me = await requirePerson(req, ctx.db);
    const { id } = IdParams.parse(req.params);
    const machine = await right.machine(me, id);
    const nodes = await right.nodes(me, machine);
    if (!nodes.length) throw offline();
    return { plan: await planMachine(ctx, machine.id, me.id, nodes, offline) };
  });

  app.post('/api/machines/:id/disk-cleanup', async req => {
    const me = await requirePerson(req, ctx.db);
    const { id } = IdParams.parse(req.params);
    const { previewAt, unsaved = [] } = CleanBody.parse(req.body ?? {});
    const machine = await right.machine(me, id);
    const nodes = await right.nodes(me, machine);
    const checked = peekPreview(ctx, machine.id, me.id, previewAt);
    if (!checked) throw stale();
    const chosen = chosenOf(checked, unsaved);
    if (!nodes.length || !hasOnlinePreviewNode(checked, nodes)) throw offline();
    const preview = takePreview(ctx, machine.id, me.id, previewAt);
    if (!preview) throw stale();
    const result = await cleanMachine(ctx, preview, nodes, areasNow(), chosen);
    if (result === 'stale_plan') throw stale();
    if (!result) throw offline();
    return { result };
  });
}
