/* 0185 gives a one-shot call a mark of its own for waiting while its machine updates, and the branch it clones and whether it
   only reads it, for when it goes out later (#2295, 3); and a node since when it runs in a new container (#2295, 4). Jobs and nodes from before keep
   what they hold: no job waits, and no node is said to run in a new container. The jobs that wait have an index. */
import { sql } from 'drizzle-orm';
import { drizzle } from 'drizzle-orm/pglite';
import { migrate } from 'drizzle-orm/pglite/migrator';
import { expect, it, onTestFinished } from 'vitest';
import { freshPglite } from './helpers-db.js';
import { migrationsBefore, migrationsThrough } from './migrations-before.js';

const COMPANY = '00000000-0000-4000-8000-000000000101';
const PERSON = '00000000-0000-4000-8000-000000000102';
const PLAN = '00000000-0000-4000-8000-000000000103';
const MACHINE = '00000000-0000-4000-8000-000000000104';

it('keeps the jobs and nodes from before, none of them waiting or in a new container, and indexes the jobs that wait', async () => {
  const client = await freshPglite();
  onTestFinished(() => client.close());
  const db = drizzle(client);
  await migrate(db, { migrationsFolder: await migrationsBefore('machine_waits_and_containers') });
  await client.exec(`
    insert into companies (id, name) values ('${COMPANY}', 'Retained company');
    insert into people (id, company_id, name, email, status, scope_kind) values ('${PERSON}', '${COMPANY}', 'Plan owner', 'owner@example.com', 'active', 'company');
    insert into subscriptions (id, company_id, provider, kind, label, owner_person_id, status) values ('${PLAN}', '${COMPANY}', 'claude', 'personal', 'Retained plan', '${PERSON}', 'ready');
    insert into jobs (company_id, subscription_id, kind, prompt, timeout_ms, status) values
      ('${COMPANY}', '${PLAN}', 'call', 'Count the words.', 0, 'queued'),
      ('${COMPANY}', '${PLAN}', 'call', 'Check the links.', 60000, 'done');
    insert into machines (id, company_id, person_id, machine_key, hostname) values ('${MACHINE}', '${COMPANY}', '${PERSON}', 'retained-machine-key', 'desk');
    insert into nodes (company_id, machine_id, subscription_id, key_hash, status, version, boot) values
      ('${COMPANY}', '${MACHINE}', '${PLAN}', 'retained-key-hash', 'ready', '0.45.11', '{"startedAt": "2026-11-30T08:00:00.000Z", "machineUpAt": "2026-11-30T07:00:00.000Z", "container": "c0ffee000001"}');
  `);
  const through = { migrationsFolder: await migrationsThrough('machine_waits_and_containers') };
  await migrate(db, through);
  const rows = async () => (await db.execute(sql`select prompt, status, timeout_ms, waits_for_machine from jobs order by prompt`)).rows;
  expect(await rows()).toEqual([
    { prompt: 'Check the links.', status: 'done', timeout_ms: 60000, waits_for_machine: null },
    { prompt: 'Count the words.', status: 'queued', timeout_ms: 0, waits_for_machine: null },
  ]);
  expect((await db.execute(sql`select indexdef from pg_indexes where indexname = 'jobs_calls_waiting_for_machine'`)).rows).toEqual([
    { indexdef: expect.stringMatching(/\(waits_for_machine\) WHERE \(waits_for_machine IS NOT NULL\)$/) },
  ]);
  const added = await db.execute(sql`select table_name, column_name, data_type, is_nullable, column_default from information_schema.columns where (table_name, column_name) in (('one_shot_calls', 'branch'), ('one_shot_calls', 'read'), ('nodes', 'container_since')) order by table_name, column_name`);
  expect(added.rows).toEqual([
    { table_name: 'nodes', column_name: 'container_since', data_type: 'timestamp with time zone', is_nullable: 'YES', column_default: null },
    { table_name: 'one_shot_calls', column_name: 'branch', data_type: 'text', is_nullable: 'YES', column_default: null },
    { table_name: 'one_shot_calls', column_name: 'read', data_type: 'boolean', is_nullable: 'NO', column_default: 'false' },
  ]);
  expect((await db.execute(sql`select version, boot->>'container' as container, container_since from nodes`)).rows).toEqual([{ version: '0.45.11', container: 'c0ffee000001', container_since: null }]);
  await migrate(db, through);
  expect(await rows()).toHaveLength(2);
});
