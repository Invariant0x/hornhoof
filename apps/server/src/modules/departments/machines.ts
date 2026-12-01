import { sql, type SQL } from 'drizzle-orm';
import type { Db } from '../../db/client.js';
import { rowsOf } from '../../db/result-rows.js';

/* The machines that work for a department (#2194), as its owner or the CEO ticks them on a machine's card: the files of
   the department's tasks are kept there first, and its employees' turns go to their plans' nodes there. A machine that
   works for a department works for the parts of it too, so each department here is looked at with those above it. A tick
   counts only while the machine's owner, active, has that department itself, looked at each time it is read: one whose
   owner came to see less, or left, stays ticked and counts for nothing until they have it again. */

type Tx = Pick<Db, 'execute'>;
const listOf = (values: string[]): string => `{${values.join(',')}}`;
const arrayOf = (value: string[] | string | null): string[] =>
  Array.isArray(value) ? value : value ? value.replace(/^\{|\}$/g, '').split(',').filter(Boolean) : [];

/* Whether the owner of machine m, active, has the department itself: the whole company, or that department in their
   access, as auth/access.ts listsDepartment says; a team or a product of it is not the department. */
const ownerHas = (department: SQL): SQL => sql`EXISTS (SELECT 1 FROM public.people o WHERE o.id = m.person_id AND o.status = 'active'
  AND (o.scope_kind = 'company' OR EXISTS (SELECT 1 FROM public.person_access oa WHERE oa.person_id = o.id AND oa.department_id = ${department})))`;

/* Whether the tick md of machine m counts now. */
export const tickCounts: SQL = ownerHas(sql`md.department_id`);

/* Who a file is put there for, before a row names it: the task it goes on, and the agent who puts it. */
export type FileOwner = { taskId?: string | null; agentId?: string | null };

/* The departments these rows (key, department) name and those above each, as (key, id). */
const upFrom = (own: SQL): SQL => sql`WITH RECURSIVE own (key, id) AS (${own}),
  up (key, id) AS (SELECT key, id FROM own WHERE id IS NOT NULL
    UNION SELECT up.key, d.parent_id FROM up JOIN public.departments d ON d.id = up.id WHERE d.parent_id IS NOT NULL)`;

/* The department of a task, else of the agent: whose work a file is. */
const departmentOf = (task: SQL, agent: SQL): SQL =>
  sql`coalesce((SELECT t.department_id FROM public.tasks t WHERE t.id = ${task}), (SELECT g.department_id FROM public.agents g WHERE g.id = ${agent}))`;

/* The departments each file is of, with those above them: the department of each task a row names it on, else of the
   agent who put it there, and the owner's of a file not named yet. */
export async function fileDepartments(db: Tx, sha256s: string[], owner: FileOwner = {}): Promise<Map<string, string[]>> {
  if (sha256s.length === 0) return new Map();
  const named = sql`SELECT a.sha256, ${departmentOf(sql`a.task_id`, sql`a.agent_id`)} FROM public.attachments a WHERE a.sha256 = ANY(${listOf(sha256s)}::text[])`;
  const own = owner.taskId || owner.agentId
    ? sql`${named} UNION SELECT s.sha256, ${departmentOf(sql`${owner.taskId ?? null}::uuid`, sql`${owner.agentId ?? null}::uuid`)} FROM unnest(${listOf(sha256s)}::text[]) AS s (sha256)`
    : named;
  const rows = rowsOf<{ key: string; ids: string[] | string }>(await db.execute(sql`${upFrom(own)} SELECT key, array_agg(id) AS ids FROM up GROUP BY key`));
  return new Map(rows.map(row => [row.key, arrayOf(row.ids)]));
}

/* The machines that work for an agent's department or one above it, by a tick that counts, each with its id in the
   network, which names its built-in node. keys: only those whose owner, active, sees the whole company now, as one who
   holds the company's data does (copies/holds.ts), since a company key travels with each turn to the built-in node, and
   a machine that kept the data and its node key from before its owner came to see less still signs that node in. */
export async function agentMachines(db: Tx, agentId: string, opts: { keys?: boolean } = {}): Promise<{ id: string; networkId: string | null }[]> {
  const own = sql`SELECT g.id, g.department_id FROM public.agents g WHERE g.id = ${agentId}`;
  const owner = opts.keys
    ? sql` JOIN public.people p ON p.id = m.person_id AND p.status = 'active' AND (p.is_owner OR p.scope_kind = 'company')`
    : sql``;
  return rowsOf<{ id: string; network_id: string | null }>(
    await db.execute(sql`${upFrom(own)} SELECT DISTINCT m.id, m.network_id FROM up JOIN public.machine_departments md ON md.department_id = up.id
      JOIN public.machines m ON m.id = md.machine_id AND m.revoked_at IS NULL AND ${tickCounts}${owner} ORDER BY m.id`),
  ).map(row => ({ id: row.id, networkId: row.network_id }));
}

/* The machines ticked for an agent's department or one above it by ticks none of which counts now: their owner lost the
   department, so they take none of the agent's turns (#2324) until they have it again or the tick goes. A machine with
   another tick for it that counts is not one of them, nor one ticked only for other departments. */
export async function idleMachines(db: Tx, agentId: string): Promise<Set<string>> {
  const own = sql`SELECT g.id, g.department_id FROM public.agents g WHERE g.id = ${agentId}`;
  return new Set(rowsOf<{ id: string }>(
    await db.execute(sql`${upFrom(own)} SELECT m.id FROM up JOIN public.machine_departments md ON md.department_id = up.id
      JOIN public.machines m ON m.id = md.machine_id GROUP BY m.id HAVING NOT bool_or(${tickCounts})`),
  ).map(row => row.id));
}

/* The top-level departments of the company with employees, in them or in their parts, that no machine keeping files
   works for: their files and turns go to the company's other machines. keeping: the machines that keep files now, as
   the store sees them (files/place.ts seats), so one ticked that keeps none, as one with no keeper or the one the store's
   backup keeps apart from the live copies, leaves its departments here. */
export async function departmentsWithoutMachine(db: Tx, companyId: string, keeping: string[]): Promise<{ id: string; name: string | null; templateKey: string | null }[]> {
  const own = sql`SELECT g.id, g.department_id FROM public.agents g WHERE g.company_id = ${companyId} AND g.removed_at IS NULL`;
  return rowsOf<{ id: string; name: string | null; template_key: string | null }>(
    await db.execute(sql`${upFrom(own)} SELECT d.id, d.name, d.template_key FROM public.departments d
      WHERE d.company_id = ${companyId} AND d.parent_id IS NULL AND EXISTS (SELECT 1 FROM up WHERE up.id = d.id)
      AND NOT EXISTS (SELECT 1 FROM public.machine_departments md JOIN public.machines m ON m.id = md.machine_id AND m.revoked_at IS NULL
        WHERE md.department_id = d.id AND m.id = ANY(${listOf(keeping)}::uuid[]) AND ${tickCounts})
      ORDER BY d.position, d.created_at`),
  ).map(row => ({ id: row.id, name: row.name, templateKey: row.template_key }));
}

/* The departments each machine of the company works for. */
export async function departmentsOfMachines(db: Tx, companyId: string): Promise<Map<string, string[]>> {
  const rows = rowsOf<{ machine_id: string; department_id: string }>(
    await db.execute(sql`SELECT machine_id, department_id FROM public.machine_departments WHERE company_id = ${companyId} ORDER BY created_at, department_id`),
  );
  const by = new Map<string, string[]>();
  for (const row of rows) by.set(row.machine_id, [...(by.get(row.machine_id) ?? []), row.department_id]);
  return by;
}

/* The departments each machine of the company is ticked for that count for nothing now, as its owner does not have them. */
export async function idleTicks(db: Tx, companyId: string): Promise<Map<string, string[]>> {
  const rows = rowsOf<{ machine_id: string; department_id: string }>(
    await db.execute(sql`SELECT md.machine_id, md.department_id FROM public.machine_departments md JOIN public.machines m ON m.id = md.machine_id
      WHERE md.company_id = ${companyId} AND NOT ${tickCounts} ORDER BY md.created_at, md.department_id`),
  );
  const by = new Map<string, string[]>();
  for (const row of rows) by.set(row.machine_id, [...(by.get(row.machine_id) ?? []), row.department_id]);
  return by;
}

/* Those of these departments the machine's owner, active, does not have itself: a tick of one would count for nothing. */
export async function lackedByOwner(db: Tx, machineId: string, departmentIds: string[]): Promise<string[]> {
  if (departmentIds.length === 0) return [];
  return rowsOf<{ id: string }>(
    await db.execute(sql`SELECT d.id FROM unnest(${listOf(departmentIds)}::uuid[]) AS d (id) JOIN public.machines m ON m.id = ${machineId}
      WHERE NOT ${ownerHas(sql`d.id`)} ORDER BY d.id`),
  ).map(row => row.id);
}

/* Sets which of the departments a person may name the machine works for: those of them it is to work for, and no other
   of them. A department the person may not name stays as it was. */
export async function setMachineDepartments(db: Tx, machine: { id: string; companyId: string }, chosen: string[], named: string[]): Promise<void> {
  const left = named.filter(id => !chosen.includes(id));
  if (left.length) await db.execute(sql`DELETE FROM public.machine_departments WHERE machine_id = ${machine.id} AND department_id = ANY(${listOf(left)}::uuid[])`);
  if (chosen.length) {
    await db.execute(sql`INSERT INTO public.machine_departments (machine_id, department_id, company_id)
      SELECT ${machine.id}, unnest(${listOf(chosen)}::uuid[]), ${machine.companyId} ON CONFLICT DO NOTHING`);
  }
}
