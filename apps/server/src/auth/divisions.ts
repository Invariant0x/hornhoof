import { and, eq, isNull } from 'drizzle-orm';
import type { Db } from '../db/client.js';
import { divisions } from '../db/schema.js';
import { only } from '../db/selections.js';
import { ApiError } from '../errors.js';
import { actsAsCeo } from './decisions.js';
import type { Person } from './session.js';

type Who = Pick<Person, 'id' | 'companyId' | 'status' | 'scopeKind' | 'isOwner' | 'isCeoDelegate'>;

/* The division of the person's company, while it is there. */
async function divisionOf(db: Pick<Db, 'select'>, me: Who, divisionId: string): Promise<{ ownerPersonId: string | null } | undefined> {
  const [division] = await db.select(only(divisions, 'ownerPersonId')).from(divisions)
    .where(and(eq(divisions.id, divisionId), eq(divisions.companyId, me.companyId), isNull(divisions.removedAt)));
  return division;
}

/* The CEO, the CEO delegate, or the division's named owner while active. */
const leads = (me: Who, division: { ownerPersonId: string | null }): boolean => actsAsCeo(me) || (me.status === 'active' && division.ownerPersonId === me.id);

/* Whether the person runs this division's own level, its manager, pipelines and tasks: the CEO, the CEO delegate, or the
   person the CEO named for it while they are active. The inside of its departments never comes with it: each department
   answers to its own owner, and a department's owner runs nothing of the division it is in (#2470). */
export async function runsDivision(db: Pick<Db, 'select'>, me: Who, divisionId: string): Promise<boolean> {
  const division = await divisionOf(db, me, divisionId);
  return division ? leads(me, division) : false;
}

/* People who see the whole company change any division, as they change any department; a division's owner changes their
   own. A division of another company, or one gone, is not there. */
export async function requireDivisionChanger(db: Pick<Db, 'select'>, me: Who, divisionId: string): Promise<void> {
  const division = await divisionOf(db, me, divisionId);
  if (!division) throw new ApiError(404, 'not_found', 'This division does not exist.', 'division_unknown');
  if (me.scopeKind === 'company' || leads(me, division)) return;
  throw new ApiError(403, 'forbidden', "Only this division's owner or people with access to the whole company can do this.", 'division_owner_only');
}
