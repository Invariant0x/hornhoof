import { randomBytes, randomUUID } from 'node:crypto';
import { expect, it } from 'vitest';
import { loadConfig } from '../../src/config.js';
import type { Db } from '../../src/db/client.js';
import { factsOf, sameShape } from '../../src/modules/merge/facts.js';
import { queryOf } from '../../src/modules/merge/leader.js';
import { ownSource } from '../../src/modules/merge/source.js';
import { atThisVersion, postgresWorkbenches } from '../../src/modules/merge/upgrade.js';
import { TEST_SECRET } from '../helpers-basic.js';
import { migrationsBefore } from '../migrations-before.js';
import { privatePostgres, type PostgresFixture } from './helpers.js';

const [ACME, IVAN, DEV, ANA, FIRST, SERVER, MERGE] = Array.from({ length: 7 }, () => randomUUID()) as [string, string, string, string, string, string, string];
const SERVER_NET = 'c1d2e3f4'.repeat(8);
/* The server's clock: how long ago its machine said how much room it has is counted on it alone. */
const NOW = Date.parse('2025-01-02T03:04:05.000Z');
/* A title no way of writing a value as text may change. */
const TITLE = 'Quotes " \' and back\\slash, a {brace}, a comma, ünïcode, NULL,\nand a second line';

const workingCopies = async (server: PostgresFixture): Promise<string[]> =>
  (await server.admin.query<{ name: string }>("SELECT datname AS name FROM pg_database WHERE datname = $1", [`hornhoof_merge_${MERGE.replaceAll('-', '')}`])).rows.map(row => row.name);

it('reads an older database from a working copy of its own brought to this version, every value as it was, and removes the copy', async () => {
  const server = await privatePostgres();
  const old = await privatePostgres({ migrations: await migrationsBefore('task_responsible_agent') });
  const bytes = Buffer.concat([randomBytes(2048), Buffer.from(Array.from({ length: 256 }, (_, at) => at))]);
  await old.admin.query(`
    INSERT INTO companies (id, name) VALUES ('${ACME}', 'Acme');
    INSERT INTO people (id, company_id, name, email, status, scope_kind, is_owner) VALUES ('${IVAN}', '${ACME}', 'Ivan', 'owner@acme.test', 'active', 'company', true);
    INSERT INTO departments (id, company_id, template_key, role_code, position) VALUES ('${DEV}', '${ACME}', 'development', 'DEV', 1);
    INSERT INTO agents (id, company_id, kind, name, model, department_id) VALUES ('${ANA}', '${ACME}', 'worker', 'Ana', '', '${DEV}');
    ALTER TABLE attachments ADD COLUMN bytes bytea;
  `);
  await old.admin.query(`INSERT INTO tasks (id, company_id, number, title, department_id, status, created_at) VALUES ($1, $2, 1, $3, $4, 'open', '2025-01-02 03:04:05.123456+00')`, [FIRST, ACME, TITLE, DEV]);
  await old.admin.query("SELECT setval('public.task_events_id_seq', 4242)");
  await old.admin.query(`INSERT INTO attachments (id, company_id, agent_id, media_type, size, task_id, bytes) VALUES ($1, $2, $3, 'application/octet-stream', $4, $5, $6)`, [randomUUID(), ACME, ANA, bytes.length, FIRST, bytes]);
  await server.admin.query(`INSERT INTO companies (id, name) VALUES ('${ACME}', 'Acme');
    INSERT INTO people (id, company_id, name, email, status, scope_kind, is_owner) VALUES ('${IVAN}', '${ACME}', 'Ivan', 'owner@acme.test', 'active', 'company', true);`);
  await server.admin.query(`INSERT INTO machines (id, company_id, person_id, machine_key, hostname, role, network_id, disk_free, report_at) VALUES ($1, $2, $3, 'server-key', 'server', 'data', $4, $5, $6)`, [SERVER, ACME, IVAN, SERVER_NET, 2 ** 50, new Date(NOW).toISOString()]);

  const config = loadConfig({ HORNHOOF_SECRET: TEST_SECRET, DATABASE_URL: server.url, HORNHOOF_MACHINE_ID: SERVER_NET });
  const db = server.db as unknown as Db;
  const benches = postgresWorkbenches(db, config);
  const source = await ownSource(old.url, old.name, 'the old database');
  const { source: copy, upgraded } = await atThisVersion({ db, config, clock: () => NOW }, MERGE, source, benches);
  server.cleanup(() => benches.sweep());

  expect(upgraded).toBe(true);
  expect(await workingCopies(server)).toHaveLength(1);
  expect(sameShape(await factsOf(queryOf(db)), await factsOf(copy.query))).toBeNull();
  const [task] = await copy.query<{ title: string; created: string; responsible: string | null }>(
    `SELECT title, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US') AS created, responsible_agent_id AS responsible FROM public.tasks`,
  );
  expect(task).toEqual({ title: TITLE, created: '2025-01-02 03:04:05.123456', responsible: null });
  expect(await copy.query<{ at: string }>('SELECT last_value::text AS at FROM public.task_events_id_seq')).toEqual([{ at: '4242' }]);
  const [file] = await copy.query<{ bytes: Buffer }>('SELECT bytes FROM public.attachments');
  expect(file!.bytes.equals(bytes)).toBe(true);
  /* The old database was only read. */
  expect((await old.admin.query<{ n: number }>("SELECT count(*)::int AS n FROM information_schema.columns WHERE table_name = 'tasks' AND column_name = 'responsible_agent_id'")).rows[0]!.n).toBe(0);

  await copy.close();
  expect(await workingCopies(server)).toEqual([]);

  /* What an app that stopped in the middle of a merge left goes at the next look. */
  await benches.make(MERGE);
  expect(await workingCopies(server)).toHaveLength(1);
  await benches.sweep();
  expect(await workingCopies(server)).toEqual([]);
});
