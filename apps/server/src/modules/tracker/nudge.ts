import { and, eq, inArray, isNotNull, isNull, lt, ne, or, sql, type SQL } from 'drizzle-orm';
import type { Ctx } from '../../app.js';
import type { Db } from '../../db/client.js';
import { agents, departments } from '../../db/schema.js';
import type { Templates } from '../templates/load.js';

/* A round comes this long after the change that asks for it, so that many changes at once make one round. */
const AFTER_CHANGE_MINUTES = 5;
/* And never sooner than this after the last round. */
const BETWEEN_ROUNDS_MINUTES = 15;
/* A timer this long or longer is a schedule of its own: no change brings its round nearer. */
const OWN_SCHEDULE_MINUTES = 24 * 60;

/* The skills that let an employee keep the tracker. */
const trackerSkills = (templates: Templates): string[] => [...templates.skills.values()].filter(s => s.grants.includes('tracker')).map(s => s.id);

/* Who keeps the tracker of a place: the employees of its department or of that department's products, and the project
   manager of the division the department is in; of a division's own task, that manager (#2484). None: nobody does. */
async function keepersOf(db: Db, place: { departmentId: string | null; divisionId?: string | null }): Promise<SQL | undefined> {
  const managerOf = (divisionId: string) => and(eq(agents.divisionId, divisionId), eq(agents.kind, 'manager'));
  if (!place.departmentId) return place.divisionId ? managerOf(place.divisionId) : undefined;
  const [dept] = await db.select({ top: sql<string>`coalesce(${departments.parentId}, ${departments.id})` }).from(departments).where(eq(departments.id, place.departmentId));
  if (!dept) return undefined;
  const [top] = await db.select({ divisionId: departments.divisionId }).from(departments).where(eq(departments.id, dept.top));
  const products = db.select({ id: departments.id }).from(departments).where(eq(departments.parentId, dept.top));
  return or(eq(agents.departmentId, dept.top), inArray(agents.departmentId, products), top?.divisionId ? managerOf(top.divisionId) : undefined);
}

/* A task or goal of a department, or a division's own task, was made or changed status: the employees who keep its
   tracker, on a timer shorter than a day, look soon. Their next round comes a few minutes on, never sooner than a while
   after their last round, and a round due sooner stays as it is. The one who made the change does not wake itself; one
   whose timer never ran keeps its first round. */
export async function nudgeTrackerKeepers(ctx: { db: Db } & Partial<Pick<Ctx, 'templates' | 'clock'>>, place: { companyId: string; departmentId: string | null; divisionId?: string | null }, except?: string | null): Promise<void> {
  if (!ctx.templates) return;
  const skills = trackerSkills(ctx.templates);
  if (!skills.length) return;
  const keepers = await keepersOf(ctx.db, place);
  if (!keepers) return;
  const minutes = (n: SQL | number) => sql`make_interval(mins => ${n})`;
  /* Now by the server's clock, which tests move, not the database's. */
  const now = new Date((ctx.clock ?? Date.now)()).toISOString();
  const soon = sql`greatest(${agents.timerAt} + ${minutes(BETWEEN_ROUNDS_MINUTES)}, ${now}::timestamptz + ${minutes(AFTER_CHANGE_MINUTES)})`;
  await ctx.db
    .update(agents)
    .set({ timerNudgedAt: sql`least(coalesce(${agents.timerNudgedAt}, 'infinity'::timestamptz), ${soon})` })
    .where(
      and(
        eq(agents.companyId, place.companyId),
        keepers,
        isNotNull(agents.timerAt),
        lt(agents.timerMinutes, OWN_SCHEDULE_MINUTES),
        isNull(agents.removedAt),
        sql`${agents.skills} ?| array[${sql.join(skills.map(s => sql`${s}`), sql`, `)}]::text[]`,
        /* Only sooner than its own round would come anyway. */
        sql`${soon} < ${agents.timerAt} + ${minutes(sql`${agents.timerMinutes}`)}`,
        except ? ne(agents.id, except) : undefined,
      ),
    );
}
