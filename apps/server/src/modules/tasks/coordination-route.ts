import { taskRoutes } from '../../db/schema.js';
import type { Route } from './route-records.js';
import type { Task, Tx } from './state.js';

/* A route with no Security stage. */
export const NO_SECURITY: Route['state']['security'] = { required: false, reason: null, addedBy: null };

/* A result made of the accepted results under it: no stage and no candidate of its own. It imports none of the tasks' moves,
   so what runs inside one, as the hand-on of a division's pipeline does (divisions/handoff.ts), makes such a route too. */
export async function createCoordinationRoute(tx: Tx, task: Task): Promise<void> {
  await tx.insert(taskRoutes).values({ taskId: task.id, companyId: task.companyId, paths: [], state: {
    kind: 'development_echelons', version: 1, resultKind: 'coordination', stage: null, phase: 'active', candidateId: null, assignment: null, stages: [], abilities: {}, security: NO_SECURITY,
  } });
}
