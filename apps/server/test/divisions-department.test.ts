import { describe, expect, it } from 'vitest';
import { departmentsHad, requireDepartmentHad, runsDepartment } from '../src/auth/departments.js';
import type { Person } from '../src/auth/session.js';
import { agents, companies, departments, divisions, people, personAccess, tasks, turns } from '../src/db/schema.js';
import { departmentHead } from '../src/modules/tasks/echelons-assign.js';
import { slotCapacity } from '../src/modules/tasks/slots.js';
import { loadTask } from '../src/modules/tasks/state.js';
import { stuckRecipient } from '../src/modules/tasks/stuck-route.js';
import { openTurnOf, topDepartment } from '../src/modules/tasks/turn-department.js';
import { openTestDb } from './helpers-db.js';

/* (a) of #2470: a department in a division works as a department in none does. Its head, turn, slots, owner's rights
   and the person's list of departments are its own, as they are next door for the same department outside a division
   (#2475). */

type Db = Awaited<ReturnType<typeof openTestDb>>['db'];

const person = (id: string, companyId: string): Person =>
  ({ id, companyId, name: 'Olga', email: null, title: '', status: 'active', scopeKind: 'listed', isOwner: false, isCeoDelegate: false });

/* A department as Development has one: a repository, a cap of two slots, a head, two developers, an open turn and a task. */
async function department(db: Db, companyId: string, name: string, number: number, divisionId: string | null, ownerPersonId: string) {
  const [dept] = await db.insert(departments).values({ companyId, name, roleCode: 'DEV', templateKey: 'development', divisionId, ownerPersonId, repoUrl: 'https://example.com/acme/site.git', repoBranch: 'main', slotCap: 2 }).returning();
  const [head] = await db.insert(agents).values({ companyId, kind: 'head', name: `${name} head`, model: 'opus', departmentId: dept!.id, roleKey: 'DEV-HEAD' }).returning();
  const [developer] = await db.insert(agents).values({ companyId, kind: 'worker', name: `${name} developer`, model: 'opus', departmentId: dept!.id, roleKey: 'DEV-ENG' }).returning();
  await db.insert(agents).values({ companyId, kind: 'worker', name: `${name} second developer`, model: 'opus', departmentId: dept!.id, roleKey: 'DEV-ENG' });
  const [turn] = await db.insert(turns).values({ companyId, departmentId: dept!.id, number: 1, goal: 'Ship it', status: 'open' }).returning();
  const [task] = await db.insert(tasks).values({ companyId, number, title: `Fix ${name}`, departmentId: dept!.id, assigneeAgentId: developer!.id }).returning();
  return { dept: dept!, head: head!, developer: developer!, turn: turn!, task: await loadTask(db, task!.id) };
}

/* What the department is to the rest of Hornhoof, told by its own ids, so that two departments compare. */
async function howItWorks(db: Db, owner: Person, d: Awaited<ReturnType<typeof department>>) {
  const own = (id: string | null | undefined) => (id === d.dept.id ? 'itself' : id === d.head.id ? 'its head' : id === d.turn.id ? 'its turn' : id ?? null);
  return {
    top: own((await topDepartment(db, d.dept.id))?.id),
    turn: own((await openTurnOf(db, d.dept.companyId, d.dept.id))?.id),
    stuckGoesTo: own((await stuckRecipient(db, d.developer, d.task))?.id),
    resultsGoTo: own(await departmentHead(db, d.task)),
    slots: await slotCapacity(db, d.dept.id),
    ownerRunsIt: await runsDepartment(db, owner, d.dept.id),
    ownerHasIt: (await departmentsHad(db, owner)).some(had => had.id === d.dept.id),
    opens: own((await requireDepartmentHad(db, owner, d.dept.id)).id),
  };
}

describe('a department in a division (#2475)', () => {
  it('works as the same department in no division does', async () => {
    const { db } = await openTestDb();
    const [acme] = await db.insert(companies).values({ name: 'Acme' }).returning();
    const [ownerRow] = await db.insert(people).values({ companyId: acme!.id, name: 'Olga', email: 'olga@example.com', status: 'active', scopeKind: 'listed' }).returning();
    const owner = person(ownerRow!.id, acme!.id);
    const [product] = await db.insert(divisions).values({ companyId: acme!.id, name: 'Product' }).returning();
    const inside = await department(db, acme!.id, 'Site', 1, product!.id, owner.id);
    const alone = await department(db, acme!.id, 'App', 2, null, owner.id);
    await db.insert(personAccess).values([{ companyId: acme!.id, personId: owner.id, departmentId: inside.dept.id }, { companyId: acme!.id, personId: owner.id, departmentId: alone.dept.id }]);

    const expected = { top: 'itself', turn: 'its turn', stuckGoesTo: 'its head', resultsGoTo: 'its head', slots: 2, ownerRunsIt: true, ownerHasIt: true, opens: 'itself' };
    expect(await howItWorks(db, owner, alone)).toEqual(expected);
    expect(await howItWorks(db, owner, inside)).toEqual(expected);
  });
});
