import { drizzle } from 'drizzle-orm/pglite';
import { migrate } from 'drizzle-orm/pglite/migrator';
import { describe, expect, it, onTestFinished } from 'vitest';
import { freshPglite, ownDatabases } from './helpers-db.js';
import { migrationsBefore, migrationsThrough } from './migrations-before.js';

ownDatabases();

const COMPANY = '00000000-0000-4000-8000-000000243701';
const DEPARTMENT = '00000000-0000-4000-8000-000000243702';
const TURN = '00000000-0000-4000-8000-000000243703';
const TASK = '00000000-0000-4000-8000-000000243704';

/* A database of the build before the migration with a department that keeps a repository, its open turn and a task in it.
   Made-up names. */
async function before() {
  const client = await freshPglite();
  onTestFinished(() => client.close());
  await migrate(drizzle(client), { migrationsFolder: await migrationsBefore('turn_deadline') });
  await client.exec(`
    INSERT INTO companies (id, name) VALUES ('${COMPANY}', 'Company');
    INSERT INTO departments (id, company_id, template_key, role_code, repo_url) VALUES ('${DEPARTMENT}', '${COMPANY}', 'development', 'DEV', 'https://github.com/acme/shop.git');
    INSERT INTO turns (id, company_id, department_id, number, goal, status, opened_at) VALUES ('${TURN}', '${COMPANY}', '${DEPARTMENT}', 47, 'Turn', 'open', now());
    INSERT INTO tasks (id, company_id, department_id, number, title, status, closed_at, turn_id) VALUES ('${TASK}', '${COMPANY}', '${DEPARTMENT}', 1, 'Done', 'done', now(), '${TURN}');
  `);
  await migrate(drizzle(client), { migrationsFolder: await migrationsThrough('turn_deadline') });
  return client;
}

/* #2437 and note #86: the migration only adds a department's turn length and a turn's deadline task with what CI said of it,
   all of which may stay empty. A database at the build before keeps its rows, and a build from before it, which names only
   the columns it knows, still writes and reads its departments, turns and tasks on a database that has them. */
describe('the deadline of a turn (#2437)', () => {
  it('keeps the departments and turns of a database before it, with no length set and no deadline task', async () => {
    const client = await before();
    expect((await client.query(`SELECT turn_max_hours FROM departments WHERE id = '${DEPARTMENT}'`)).rows).toEqual([{ turn_max_hours: null }]);
    expect((await client.query(`SELECT status, deadline_task_id, deadline_ci FROM turns WHERE id = '${TURN}'`)).rows).toEqual([{ status: 'open', deadline_task_id: null, deadline_ci: null }]);
  });

  it('lets a build from before it write and read its departments, turns and tasks as before', async () => {
    const client = await before();
    await client.exec(`
      INSERT INTO departments (company_id, template_key, role_code) VALUES ('${COMPANY}', 'sales', 'SAL');
      UPDATE turns SET status = 'closed', closed_at = now(), version = 'v1.0.0', commit = '${'a'.repeat(40)}' WHERE id = '${TURN}';
      INSERT INTO turns (company_id, department_id, number, goal, status, opened_at) VALUES ('${COMPANY}', '${DEPARTMENT}', 48, 'The next release.', 'open', now());
      UPDATE tasks SET turn_id = NULL WHERE id = '${TASK}';
      DELETE FROM tasks WHERE id = '${TASK}';
    `);
    const turns = await client.query<{ number: number; status: string; deadline_task_id: string | null }>('SELECT number, status, deadline_task_id FROM turns ORDER BY number');
    expect(turns.rows).toEqual([{ number: 47, status: 'closed', deadline_task_id: null }, { number: 48, status: 'open', deadline_task_id: null }]);
    expect((await client.query('SELECT turn_max_hours FROM departments')).rows).toEqual([{ turn_max_hours: null }, { turn_max_hours: null }]);
  });

  it('takes 12 to 336 hours or none, a deadline task only of a task there is, and applies once', async () => {
    const client = await before();
    for (const hours of [11, 337]) await expect(client.exec(`UPDATE departments SET turn_max_hours = ${hours} WHERE id = '${DEPARTMENT}'`)).rejects.toThrow(/departments_turn_max_hours/);
    for (const hours of [12, 336, 'NULL']) await client.exec(`UPDATE departments SET turn_max_hours = ${hours} WHERE id = '${DEPARTMENT}'`);
    await expect(client.exec(`UPDATE turns SET deadline_task_id = '00000000-0000-4000-8000-000000243799' WHERE id = '${TURN}'`)).rejects.toThrow(/turns_deadline_task_id_tasks_id_fk/);
    await client.exec(`UPDATE turns SET deadline_task_id = '${TASK}', deadline_ci = '{"commit":"${'b'.repeat(40)}","state":"red","line":"Red.","at":"2099-01-01T00:00:00.000Z"}' WHERE id = '${TURN}'`);
    await migrate(drizzle(client), { migrationsFolder: await migrationsThrough('turn_deadline') });
    expect((await client.query(`SELECT deadline_task_id, deadline_ci->>'state' AS state FROM turns WHERE id = '${TURN}'`)).rows).toEqual([{ deadline_task_id: TASK, state: 'red' }]);
  });
});
