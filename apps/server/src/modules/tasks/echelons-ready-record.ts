import { and, desc, eq, sql } from 'drizzle-orm';
import { z } from 'zod';
import type { Db } from '../../db/client.js';
import { taskEvents } from '../../db/schema.js';
import { ReviewSha } from './review-schema.js';
import type { Route } from './route-records.js';
import type { Task, Tx } from './state.js';

/* What a ready take-in recorded, read apart from the submission that makes one, so acceptance reads it without the
   submission reaching acceptance in turn. */
export const ReadyTakeIn = z.object({
  candidateId: z.uuid(),
  verifiedRevision: z.number().int().positive(),
  routeRevision: z.number().int().positive(),
  branch: z.string().min(1),
  line: z.string().min(1),
  from: ReviewSha,
  baseCommit: ReviewSha,
  commit: ReviewSha,
  merges: z.array(ReviewSha).min(1),
});
export type ReadyTakeIn = z.infer<typeof ReadyTakeIn>;

/* The accepted ready take-in standing on the current verified candidate at the current route revision, if any. */
export async function currentReadyTakeIn(db: Db | Tx, task: Task, route: Route): Promise<ReadyTakeIn | null> {
  if (!route.state.candidateId) return null;
  const [event] = await db.select({ data: taskEvents.data }).from(taskEvents).where(and(
    eq(taskEvents.companyId, task.companyId),
    eq(taskEvents.taskId, task.id),
    eq(taskEvents.kind, 'submitted'),
    sql`${taskEvents.data} ? 'readyTakeIn'`,
  )).orderBy(desc(taskEvents.id)).limit(1);
  const parsed = ReadyTakeIn.safeParse(event?.data.readyTakeIn);
  if (!parsed.success) return null;
  const keep = parsed.data.candidateId === route.state.candidateId && parsed.data.routeRevision === route.revision;
  return keep ? parsed.data : null;
}
