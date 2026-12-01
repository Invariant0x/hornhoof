import { drizzle } from 'drizzle-orm/pglite';
import { migrate } from 'drizzle-orm/pglite/migrator';
import { describe, expect, it, onTestFinished } from 'vitest';
import { migrationsBefore, migrationsThrough } from './migrations-before.js';
import { freshPglite } from './helpers-db.js';

const ACME = '00000000-0000-4000-8000-000000000a01';
const DEV = '00000000-0000-4000-8000-000000000b01';
const MKT = '00000000-0000-4000-8000-000000000b02';
const T = (n: number) => `00000000-0000-4000-8000-000000000c${String(n).padStart(2, '0')}`;

/* A company numbered across all its departments, as it stood before: Development and Marketing took turns of one counter. */
async function upgraded() {
  const client = await freshPglite();
  onTestFinished(() => client.close());
  await migrate(drizzle(client), { migrationsFolder: await migrationsBefore('department_turn_numbers') });
  await client.exec(`
    INSERT INTO companies(id, name) VALUES ('${ACME}', 'Acme');
    INSERT INTO departments(id, company_id, template_key, role_code, position) VALUES
      ('${DEV}', '${ACME}', 'development', 'DEV', 1), ('${MKT}', '${ACME}', 'marketing', 'MKT', 2);
    INSERT INTO turns(id, company_id, department_id, number, goal, status, opened_at, closed_at, version) VALUES
      ('${T(1)}', '${ACME}', '${DEV}', 45, 'Done', 'closed', now(), now(), 'v0.45.0'),
      ('${T(2)}', '${ACME}', '${MKT}', 46, 'Posts', 'open', now(), null, null),
      ('${T(3)}', '${ACME}', '${DEV}', 47, 'Next', 'open', now(), null, null);
  `);
  await migrate(drizzle(client), { migrationsFolder: await migrationsThrough('department_turn_numbers') });
  return client;
}

const kept = async (client: Awaited<ReturnType<typeof upgraded>>) =>
  (await client.query<{ department_id: string; number: number }>('SELECT department_id, number FROM turns ORDER BY department_id, number')).rows.map(r => [r.department_id, r.number]);

describe('the migration to turn numbers of each department', () => {
  it('keeps every turn and its number', async () => {
    expect(await kept(await upgraded())).toEqual([[DEV, 45], [DEV, 47], [MKT, 46]]);
  });

  it('lets the open turn take the next number of its department, one another department holds', async () => {
    const client = await upgraded();
    const edit = await client.query(`UPDATE turns SET number = 46 WHERE department_id = '${DEV}' AND number = 47 AND status = 'open'`);
    expect(edit.affectedRows).toBe(1);
    expect(await kept(client)).toEqual([[DEV, 45], [DEV, 46], [MKT, 46]]);
    await expect(client.query(`UPDATE turns SET number = 45 WHERE id = '${T(3)}'`)).rejects.toMatchObject({ constraint: 'turns_department_number' });
  });
});
