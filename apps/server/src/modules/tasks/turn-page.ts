import { and, count, desc, eq, inArray, isNull, lt, notInArray, or, type SQL } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import type { AgentViewer } from '../../auth/agent-view.js';
import { tasks, turns } from '../../db/schema.js';
import type { Task } from './state.js';

/* #2437: what went into a turn, a page at a time, so a turn of a thousand results opens as fast as one of ten. A page holds the
   turn's goals, the newest first, with the tasks under each of them; next is where the page after it starts, none after the
   last; total counts the goals of every page. Every task of the company shows but the work of another person's assistant's
   own agent, as seesTask (visibility.ts) says, here in the query itself, so a page and the count leave it out alike. */

export const TURN_PAGE = 50;
export const TURN_PAGE_MAX = 100;
/* How deep the tasks under a goal are looked for. */
const DEPTH = 8;

type Turn = Pick<typeof turns.$inferSelect, 'id' | 'companyId'>;
export type TurnPage = { rows: Task[]; next: number | null; total: number };

/* seesTask as a condition: no assignee or executor of them is another person's assistant's agent. */
function seen(viewer: Pick<AgentViewer, 'apart'>): SQL | undefined {
  const apart = [...viewer.apart];
  if (!apart.length) return undefined;
  return and(or(isNull(tasks.assigneeAgentId), notInArray(tasks.assigneeAgentId, apart)), or(isNull(tasks.executorAgentId), notInArray(tasks.executorAgentId, apart)));
}

/* The page of the turn's goals before the goal numbered before, or its newest ones, with the tasks under them. */
export async function turnPage(db: Ctx['db'], turn: Turn, viewer: Pick<AgentViewer, 'apart'>, at: { before?: number; limit: number }): Promise<TurnPage> {
  const goals = and(eq(tasks.companyId, turn.companyId), eq(tasks.turnId, turn.id), isNull(tasks.parentId), seen(viewer));
  const read = await db.select().from(tasks).where(and(goals, at.before === undefined ? undefined : lt(tasks.number, at.before))).orderBy(desc(tasks.number)).limit(at.limit + 1);
  const shown = read.slice(0, at.limit);
  const [all] = await db.select({ n: count() }).from(tasks).where(goals);
  const last = shown.at(-1);
  return { rows: [...shown, ...(await under(db, turn.companyId, shown.map(t => t.id), seen(viewer)))], next: read.length > at.limit && last ? last.number : null, total: all?.n ?? 0 };
}

/* The tasks under the given ones, level by level. */
async function under(db: Ctx['db'], companyId: string, ids: string[], shows: SQL | undefined): Promise<Task[]> {
  const found: Task[] = [];
  let level = ids;
  for (let depth = 0; depth < DEPTH && level.length > 0; depth++) {
    const rows = await db.select().from(tasks).where(and(eq(tasks.companyId, companyId), inArray(tasks.parentId, level), shows));
    found.push(...rows);
    level = rows.map(row => row.id);
  }
  return found;
}
