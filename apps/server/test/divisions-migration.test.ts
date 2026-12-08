import type { PGlite } from '@electric-sql/pglite';
import { sql } from 'drizzle-orm';
import { drizzle } from 'drizzle-orm/pglite';
import { describe, expect, it } from 'vitest';
import { MIGRATIONS } from '../src/db/client.js';
import { freshInstall, migrate, olderInstall, prepareInstalls } from './migrations-fixture.js';

/* Divisions group departments one level deep (#2470): the migration only adds, so a company at the previous release keeps
   every department, employee and task where it was, in no division, and what that release writes still lands (#86). */

const PREVIOUS = '0185_machine_waits_and_containers';
await prepareInstalls([PREVIOUS]);

const ACME = '00000000-0000-4000-8000-000000000001';
const OTHER = '00000000-0000-4000-8000-000000000002';
const CEO = '00000000-0000-4000-8000-000000000003';
const CONTENT = '00000000-0000-4000-8000-000000000011';
const VIDEO = '00000000-0000-4000-8000-000000000012';
const PRODUCT = '00000000-0000-4000-8000-000000000013';
const ELSEWHERE = '00000000-0000-4000-8000-000000000014';
const HEAD = '00000000-0000-4000-8000-000000000021';
const WRITER = '00000000-0000-4000-8000-000000000022';
const TASK = '00000000-0000-4000-8000-000000000031';
const MARKETING = '00000000-0000-4000-8000-000000000041';
const FOREIGN = '00000000-0000-4000-8000-000000000042';

/* A company as the previous release keeps it: two departments, a product of one, its head and an employee, and a task. */
async function previousCompany(client: PGlite): Promise<void> {
  await client.exec(`
    insert into companies (id, name) values ('${ACME}', 'Acme'), ('${OTHER}', 'Other');
    insert into people (id, company_id, name, email, status, scope_kind) values ('${CEO}', '${ACME}', 'Casey', 'casey@example.com', 'active', 'company');
    insert into departments (id, company_id, name, role_code) values ('${CONTENT}', '${ACME}', 'Content', 'MKT'), ('${VIDEO}', '${ACME}', 'Video', 'VID'),
      ('${ELSEWHERE}', '${OTHER}', 'Elsewhere', 'OPS');
    insert into departments (id, company_id, name, role_code, parent_id) values ('${PRODUCT}', '${ACME}', 'Site', 'MKT', '${CONTENT}');
    insert into agents (id, company_id, kind, name, model, department_id) values ('${HEAD}', '${ACME}', 'head', 'Hana', 'opus', '${CONTENT}'),
      ('${WRITER}', '${ACME}', 'worker', 'Wes', 'sonnet', '${CONTENT}');
    insert into tasks (id, company_id, number, title, department_id, assignee_agent_id) values ('${TASK}', '${ACME}', 1, 'Write the launch post', '${CONTENT}', '${WRITER}');
  `);
}

const rows = async (client: PGlite, table: string, columns: string) =>
  (await client.query(`select ${columns} from ${table} order by id`)).rows;

/* What the previous release reads of the company: every column it knew, row by row. */
async function previousView(client: PGlite) {
  return {
    departments: await rows(client, 'departments', 'id, company_id, name, role_code, parent_id, owner_person_id'),
    agents: await rows(client, 'agents', 'id, kind, name, model, department_id, removed_at'),
    tasks: await rows(client, 'tasks', 'id, number, title, department_id, assignee_agent_id, status'),
  };
}

const fails = (client: PGlite, statement: string) => expect(client.exec(statement)).rejects.toThrow();

async function migrated(): Promise<PGlite> {
  const client = await olderInstall(PREVIOUS);
  await previousCompany(client);
  await migrate(drizzle(client), { migrationsFolder: MIGRATIONS });
  await client.exec(`insert into divisions (id, company_id, name) values ('${MARKETING}', '${ACME}', 'Marketing'), ('${FOREIGN}', '${OTHER}', 'Foreign')`);
  return client;
}

describe('the divisions migration (#2475)', () => {
  it('keeps a previous release company as it was, every department, employee and task in no division', async () => {
    const client = await olderInstall(PREVIOUS);
    await previousCompany(client);
    const before = await previousView(client);
    await migrate(drizzle(client), { migrationsFolder: MIGRATIONS });
    await migrate(drizzle(client), { migrationsFolder: MIGRATIONS });
    expect(await previousView(client)).toEqual(before);
    expect(await rows(client, 'departments', 'division_id')).toEqual(before.departments.map(() => ({ division_id: null })));
    expect(await rows(client, 'agents', 'division_id')).toEqual([{ division_id: null }, { division_id: null }]);
    expect(await rows(client, 'tasks', 'division_id, division_stage_id')).toEqual([{ division_id: null, division_stage_id: null }]);
  });

  it('still takes what the previous release writes: a department, an employee and a task with no word of divisions', async () => {
    const client = await migrated();
    await client.exec(`
      insert into departments (id, company_id, name, role_code) values ('00000000-0000-4000-8000-000000000015', '${ACME}', 'Sales', 'SAL');
      insert into agents (company_id, kind, name, model, department_id) values ('${ACME}', 'head', 'Sam', 'opus', '00000000-0000-4000-8000-000000000015');
      insert into tasks (company_id, number, title, department_id) values ('${ACME}', 2, 'Call the lead', '00000000-0000-4000-8000-000000000015');
    `);
    expect((await client.query(`select count(*)::int as n from tasks where division_id is null`)).rows).toEqual([{ n: 2 }]);
  });

  it('installs fresh with divisions', async () => {
    const client = await freshInstall();
    expect((await client.query(`select to_regclass('divisions')::text as d, to_regclass('division_links')::text as l`)).rows).toEqual([{ d: 'divisions', l: 'division_links' }]);
  });
});

describe('a division as the database keeps it (#2475)', () => {
  it('takes departments of its company and no product, which goes with its department', async () => {
    const client = await migrated();
    await client.exec(`update departments set division_id = '${MARKETING}' where id in ('${CONTENT}', '${VIDEO}')`);
    expect(await rows(client, 'departments', 'id, division_id')).toContainEqual({ id: VIDEO, division_id: MARKETING });
    await fails(client, `update departments set division_id = '${MARKETING}' where id = '${PRODUCT}'`);
    await fails(client, `update departments set division_id = '${FOREIGN}' where id = '${CONTENT}'`);
  });

  it('has one project manager, who belongs to it and to none of its departments', async () => {
    const client = await migrated();
    await fails(client, `insert into agents (company_id, kind, name, model) values ('${ACME}', 'manager', 'Pat', 'opus')`);
    await fails(client, `insert into agents (company_id, kind, name, model, division_id, department_id) values ('${ACME}', 'manager', 'Pat', 'opus', '${MARKETING}', '${CONTENT}')`);
    await fails(client, `insert into agents (company_id, kind, name, model, division_id) values ('${ACME}', 'worker', 'Wyn', 'opus', '${MARKETING}')`);
    await fails(client, `insert into agents (company_id, kind, name, model, division_id) values ('${ACME}', 'manager', 'Pat', 'opus', '${FOREIGN}')`);
    await client.exec(`insert into agents (id, company_id, kind, name, model, division_id) values ('00000000-0000-4000-8000-000000000023', '${ACME}', 'manager', 'Pat', 'opus', '${MARKETING}')`);
    await fails(client, `insert into agents (company_id, kind, name, model, division_id) values ('${ACME}', 'manager', 'Pia', 'opus', '${MARKETING}')`);
    await client.exec(`update agents set removed_at = now() where id = '00000000-0000-4000-8000-000000000023'`);
    await client.exec(`insert into agents (company_id, kind, name, model, division_id) values ('${ACME}', 'manager', 'Pia', 'opus', '${MARKETING}')`);
  });

  it('holds its own tasks, which are in no department', async () => {
    const client = await migrated();
    await client.exec(`insert into tasks (company_id, number, title, division_id) values ('${ACME}', 3, 'Launch the campaign', '${MARKETING}')`);
    await fails(client, `insert into tasks (company_id, number, title, division_id, department_id) values ('${ACME}', 4, 'Both', '${MARKETING}', '${CONTENT}')`);
    await fails(client, `insert into tasks (company_id, number, title, division_id) values ('${ACME}', 5, 'Foreign', '${FOREIGN}')`);
  });

  it('joins the stages of one pipeline forward and back, and a stage only by a task of a department', async () => {
    const client = await migrated();
    await client.exec(`
      insert into division_pipelines (id, company_id, division_id, name, is_default) values ('00000000-0000-4000-8000-000000000051', '${ACME}', '${MARKETING}', 'Campaign', true),
        ('00000000-0000-4000-8000-000000000052', '${ACME}', '${MARKETING}', 'Other', false);
      insert into division_stages (id, company_id, pipeline_id, department_id, name) values
        ('00000000-0000-4000-8000-000000000061', '${ACME}', '00000000-0000-4000-8000-000000000051', '${CONTENT}', 'Text'),
        ('00000000-0000-4000-8000-000000000062', '${ACME}', '00000000-0000-4000-8000-000000000051', '${VIDEO}', 'Video'),
        ('00000000-0000-4000-8000-000000000063', '${ACME}', '00000000-0000-4000-8000-000000000052', '${VIDEO}', 'Cut');
      insert into division_links (company_id, pipeline_id, from_stage_id, to_stage_id, kind) values
        ('${ACME}', '00000000-0000-4000-8000-000000000051', '00000000-0000-4000-8000-000000000061', '00000000-0000-4000-8000-000000000062', 'next'),
        ('${ACME}', '00000000-0000-4000-8000-000000000051', '00000000-0000-4000-8000-000000000062', '00000000-0000-4000-8000-000000000061', 'return');
    `);
    const link = (from: string, to: string, kind: string, pipeline = '00000000-0000-4000-8000-000000000051') =>
      `insert into division_links (company_id, pipeline_id, from_stage_id, to_stage_id, kind) values ('${ACME}', '${pipeline}', '${from}', '${to}', '${kind}')`;
    await fails(client, link('00000000-0000-4000-8000-000000000061', '00000000-0000-4000-8000-000000000063', 'next'));
    await fails(client, link('00000000-0000-4000-8000-000000000061', '00000000-0000-4000-8000-000000000061', 'next'));
    await fails(client, link('00000000-0000-4000-8000-000000000061', '00000000-0000-4000-8000-000000000062', 'sideways'));
    await fails(client, link('00000000-0000-4000-8000-000000000061', '00000000-0000-4000-8000-000000000062', 'next'));
    await fails(client, `insert into division_pipelines (company_id, division_id, name, is_default) values ('${ACME}', '${MARKETING}', 'Second default', true)`);
    await client.exec(`insert into tasks (company_id, number, title, department_id, division_stage_id) values ('${ACME}', 6, 'Write it', '${CONTENT}', '00000000-0000-4000-8000-000000000061')`);
    await fails(client, `insert into tasks (company_id, number, title, division_id, division_stage_id) values ('${ACME}', 7, 'Stage of no department', '${MARKETING}', '00000000-0000-4000-8000-000000000061')`);
  });
});
