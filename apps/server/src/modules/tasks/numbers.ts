import { and, eq, inArray, isNotNull, isNull, max } from 'drizzle-orm';
import { companies, departments, tasks, turns } from '../../db/schema.js';
import { sameRepository } from '../departments/repository.js';
import type { Tx } from './state.js';

/* The last task number a company gave: the highest of its tasks, or of the numbers it gave before their rows were
   removed. The next task goes on after it. */
export async function lastTaskNumber(tx: Pick<Tx, 'select'>, companyId: string): Promise<number> {
  const [row] = await tx.select({ n: max(tasks.number) }).from(tasks).where(eq(tasks.companyId, companyId));
  const [company] = await tx.select({ used: companies.taskNumbersUsed }).from(companies).where(eq(companies.id, companyId));
  return Math.max(row?.n ?? 0, company?.used ?? 0);
}

type Releasing = Pick<typeof departments.$inferSelect, 'id' | 'companyId' | 'repoUrl'>;

/* The number a department's next turn takes: one after its own last, as every department numbers its turns alone and the
   turn's number may go into its repository's version. A branch turn-N names one piece of work, so where another department
   keeps the same repository, a number it gave is left out. */
export async function nextTurnNumber(tx: Tx, department: Releasing): Promise<number> {
  const places = await tx.select({ id: departments.id, repoUrl: departments.repoUrl }).from(departments)
    .where(and(eq(departments.companyId, department.companyId), isNull(departments.parentId), isNotNull(departments.repoUrl)));
  const { repoUrl } = department;
  const sharing = [department.id, ...(repoUrl ? places.filter(place => sameRepository(place.repoUrl!, repoUrl)).map(place => place.id) : [])];
  const given = await tx.select({ departmentId: turns.departmentId, number: turns.number }).from(turns).where(inArray(turns.departmentId, sharing));
  const taken = new Set(given.map(turn => turn.number));
  let number = given.reduce((last, turn) => (turn.departmentId === department.id ? Math.max(last, turn.number) : last), 0) + 1;
  while (taken.has(number)) number += 1;
  return number;
}
