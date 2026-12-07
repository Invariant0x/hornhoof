import { randomUUID } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { PGlite } from '@electric-sql/pglite';
import { eq, sql } from 'drizzle-orm';
import { drizzle } from 'drizzle-orm/pglite';
import { migrate } from 'drizzle-orm/pglite/migrator';
import { describe, expect, it, onTestFinished } from 'vitest';
import { applyMissingMigrations, MIGRATIONS, migrateInOrder, type Db } from '../src/db/client.js';
import { AFTER_MIGRATIONS, BEFORE_MIGRATIONS } from '../src/db/net.js';
import { attachments, machines } from '../src/db/schema.js';
import { REPORT_FRESH_MS } from '../src/modules/copies/qualify.js';
import { copyOrder } from '../src/modules/copies/slots.js';
import { writeKeeperState } from '../src/modules/keeper/state.js';
import { loadConfig } from '../src/config.js';
import { Merger } from '../src/modules/merge/merger.js';
import type { MergeSource } from '../src/modules/merge/source.js';
import { atThisVersion, postgresWorkbenches, type Workbenches } from '../src/modules/merge/upgrade.js';
import { sha256Of } from './files-fixture.js';
import { asTestDb, freshPglite } from './helpers-db.js';
import { appOn, ownDatabases } from './helpers.js';
import { TEST_SECRET } from './helpers-basic.js';
import { forkOf, pgliteSource } from './merge-fixture.js';
import { migrationsBefore } from './migrations-before.js';
import { ENDLESS_LEASE } from './prepare-environment.js';

/* Each test builds databases of its own, which a shared one would not survive. */
ownDatabases();

/* The first migration the Mac's database has not run: it adds a column to a table of the company, so the two shapes
   differ. */
const NEW = 'task_responsible_agent';
const [ACME, IVAN, DEV, ANA, FIRST, SECOND, MADE, THERE, MAC, SERVER] = Array.from({ length: 10 }, () => randomUUID()) as [string, string, string, string, string, string, string, string, string, string];
const MAC_NET = `99bb2233aabbccdd${'2'.repeat(48)}`;
const SERVER_NET = 'c1d2e3f4'.repeat(8);
const PORT = 45_678;
const GIB = 2 ** 30;
/* The server's clock in these tests: how long ago its machine said how much room it has is counted on it alone. */
const NOW = Date.parse('2025-01-02T03:04:05.000Z');

/* A database brought through the migrations of a folder, as an update of the server does it. */
async function updated(client: PGlite, folder: string): Promise<void> {
  await client.exec(BEFORE_MIGRATIONS).catch(() => undefined);
  await migrateInOrder(drizzle(client), { migrationsFolder: folder }, migrate);
  await client.exec(AFTER_MIGRATIONS);
}

const rows = (diskFree: number, reportedAgoMs: number): string => `
  INSERT INTO companies (id, name) VALUES ('${ACME}', 'Acme');
  INSERT INTO people (id, company_id, name, email, status, scope_kind, is_owner) VALUES ('${IVAN}', '${ACME}', 'Ivan', 'owner@acme.test', 'active', 'company', true);
  INSERT INTO departments (id, company_id, template_key, role_code, position) VALUES ('${DEV}', '${ACME}', 'development', 'DEV', 1);
  INSERT INTO agents (id, company_id, kind, name, model, department_id) VALUES ('${ANA}', '${ACME}', 'worker', 'Ana', '', '${DEV}');
  INSERT INTO tasks (id, company_id, number, title, department_id, status) VALUES
    ('${FIRST}', '${ACME}', 1, 'First', '${DEV}', 'open'), ('${SECOND}', '${ACME}', 2, 'Second', '${DEV}', 'open');
  INSERT INTO machines (id, company_id, person_id, machine_key, hostname, role, network_id, copy_old, copy_old_led, copy_name, copy_state) VALUES
    ('${MAC}', '${ACME}', '${IVAN}', 'mac-key', 'dev-mac', 'data', '${MAC_NET}', 1, 7, 'copy_99bb2233aabbccdd_2', 'ready');
  INSERT INTO machines (id, company_id, person_id, machine_key, hostname, role, network_id, disk_free, report_at) VALUES
    ('${SERVER}', '${ACME}', '${IVAN}', 'server-key', 'server', 'data', '${SERVER_NET}', ${diskFree}, '${new Date(NOW - reportedAgoMs).toISOString()}');
`;

/* The working copies a server makes, as databases of the test's own. */
function workbenches() {
  const made: { client: PGlite; dropped: boolean }[] = [];
  const all: Workbenches = {
    sweep: async () => undefined,
    make: async () => {
      const client = await freshPglite();
      const bench = { client, dropped: false };
      made.push(bench);
      onTestFinished(() => (bench.dropped ? undefined : client.close()));
      return {
        build: async folder => {
          await client.exec('CREATE SCHEMA drizzle; CREATE TABLE drizzle.__drizzle_migrations (id SERIAL PRIMARY KEY, hash text NOT NULL, created_at bigint)');
          await applyMissingMigrations(drizzle(client), { migrationsFolder: folder });
        },
        load: async work => {
          await client.exec('SET session_replication_role = replica');
          try {
            await work(async <T>(text: string, params?: unknown[]) => (await client.query<T>(text, params)).rows);
          } finally {
            await client.exec('RESET session_replication_role');
          }
        },
        update: () => updated(client, MIGRATIONS),
        read: label => pgliteSource(client, label),
        drop: async () => {
          bench.dropped = true;
          await client.close();
        },
      };
    },
  };
  return { made, all };
}

/* A server that led on an older version, the Mac that then led on a database of its own, and the server again, updated
   since. mac: what the Mac's database holds more than that. */
async function stand(over: { diskFree?: number; reportedAgoMs?: number; mac?: (client: PGlite) => Promise<unknown> } = {}) {
  const client = await freshPglite();
  onTestFinished(() => client.close());
  await updated(client, await migrationsBefore(NEW));
  await client.exec(ENDLESS_LEASE);
  await asTestDb(client);
  await client.exec(rows(over.diskFree ?? 100 * GIB, over.reportedAgoMs ?? 0));
  const mac = await forkOf(client);
  await updated(client, MIGRATIONS);
  await mac.client.exec(`
    UPDATE tasks SET title = 'Retitled on the Mac' WHERE id = '${FIRST}';
    INSERT INTO departments (id, company_id, role_code, position) VALUES ('${THERE}', '${ACME}', 'MAC', 2);
    INSERT INTO tasks (id, company_id, number, title, department_id, status) VALUES ('${MADE}', '${ACME}', 7, 'Made on the Mac', '${DEV}', 'open');
  `);
  await over.mac?.(mac.client);
  await client.exec(`UPDATE tasks SET title = 'Retitled on the server' WHERE id = '${SECOND}'`);
  const control = mkdtempSync(join(tmpdir(), 'hh-control-'));
  const files = mkdtempSync(join(tmpdir(), 'hh-files-'));
  onTestFinished(() => void [control, files].forEach(folder => rmSync(folder, { recursive: true, force: true })));
  const { app, db } = await appOn(client, { HORNHOOF_CONTROL_DIR: control, HORNHOOF_MACHINE_ID: SERVER_NET, FILES_DIR: files });
  writeKeeperState(control, { mode: 'lead', at: new Date().toISOString(), link: null, doors: { [MAC_NET]: PORT } });
  await app.ready();
  app.ctx.clock = () => NOW;
  const benches = workbenches();
  const peers = { open: (_port: number, label: string): Promise<MergeSource> => pgliteSource(mac.client, label) };
  const merger = new Merger(app.ctx, { list: async () => [], open: async () => Promise.reject(new Error('no kept database here')), drop: async () => undefined }, { peers, workbenches: benches.all });
  const query = async <T>(on: Db, text: ReturnType<typeof sql>): Promise<T[]> => ((await on.execute(text)) as unknown as { rows: T[] }).rows;
  return {
    app, db, mac, benches,
    look: async () => {
      await merger.discover();
      await merger.tick();
    },
    merge: async () => (await query<{ status: string; error: string | null; counts: Record<string, unknown> | null }>(db, sql`SELECT status, error, counts FROM net.merges`))[0]!,
    titles: async () => (await query<{ title: string }>(db, sql`SELECT title FROM public.tasks ORDER BY number`)).map(row => row.title),
    /* The departments but Operations, which a server that starts gives each company that lacks it. */
    departmentsOf: async () => (await query<{ code: string }>(db, sql`SELECT role_code AS code FROM public.departments WHERE role_code <> 'OPS' ORDER BY position`)).map(row => row.code),
    /* What the Mac's database says of its own version and of its company's tasks. */
    macSays: async () => (await mac.client.query<{ migrations: number; added: number; tasks: number }>(
      `SELECT (SELECT count(*)::int FROM drizzle.__drizzle_migrations) AS migrations,
         (SELECT count(*)::int FROM information_schema.columns WHERE table_name = 'tasks' AND column_name = 'responsible_agent_id') AS added,
         (SELECT count(*)::int FROM public.tasks) AS tasks`,
    )).rows[0]!,
    order: async () => copyOrder(app.ctx, (await db.select().from(machines).where(eq(machines.id, MAC)))[0]!),
  };
}

describe('the old database of a copy whose schema is older than the server', () => {
  it('is merged from a working copy brought up to the schema of the server, with nothing lost and nothing of it written', async () => {
    const s = await stand();
    const before = await s.macSays();
    await s.look();
    expect(await s.merge()).toMatchObject({ status: 'merged', error: null });
    expect(await s.titles()).toEqual(['Retitled on the Mac', 'Retitled on the server', 'Made on the Mac']);
    expect(await s.departmentsOf()).toEqual(['DEV', 'MAC']);
    expect(await s.macSays()).toEqual(before);
    expect(before.added).toBe(0);
    /* One working copy to apply it and one to check it, each gone once read. */
    expect(s.benches.made.map(bench => bench.dropped)).toEqual([true, true]);
  });

  it('stays on its machine: the machine is never told it is merged, but the name to keep it under', async () => {
    const s = await stand();
    await s.look();
    const order = await s.order();
    expect(order.old).toBe('waiting');
    expect(order.keepOld).toMatch(/^[0-9]{8}t[0-9]{6}$/);
    /* The same name at every word, while the machine still names that database. */
    expect((await s.order()).keepOld).toBe(order.keepOld);
    /* A machine that gave up its copy is not told to wipe, as a keeper of any build would wipe that database with it. */
    await s.db.update(machines).set({ uploadState: 'kept' }).where(eq(machines.id, MAC));
    expect(await s.order()).toMatchObject({ upload: 'received', keepOld: order.keepOld });
  });

  it('keeps where each sequence stood there', async () => {
    const s = await stand({ mac: mac => mac.query("SELECT setval('public.task_events_id_seq', 4242)") });
    const { source, upgraded } = await atThisVersion(s.app.ctx, randomUUID(), await pgliteSource(s.mac.client, 'the Mac'), s.benches.all);
    onTestFinished(() => source.close());
    expect(upgraded).toBe(true);
    expect(await source.query<{ at: string }>('SELECT last_value::text AS at FROM public.task_events_id_seq')).toEqual([{ at: '4242' }]);
  });

  it('is merged while the server said how much room it has as long ago as still counts', async () => {
    const s = await stand({ reportedAgoMs: REPORT_FRESH_MS });
    await s.look();
    expect(await s.merge()).toMatchObject({ status: 'merged', error: null });
  });

  it("brings the bytes a file still carries there into the company's store", async () => {
    const id = randomUUID();
    const bytes = Buffer.from('the old bytes of a file');
    const s = await stand({
      mac: async mac => {
        await mac.exec('ALTER TABLE attachments ADD COLUMN bytes bytea');
        await mac.query(`INSERT INTO attachments (id, company_id, agent_id, media_type, size, task_id, bytes) VALUES ($1, $2, $3, 'application/octet-stream', $4, $5, $6)`, [id, ACME, ANA, bytes.length, FIRST, bytes]);
      },
    });
    await s.look();
    expect(await s.merge()).toMatchObject({ status: 'merged', error: null });
    const [kept] = await s.db.select().from(attachments).where(eq(attachments.id, id));
    expect(kept!.sha256).toBe(sha256Of(bytes));
    expect((await s.app.ctx.files.bytes(s.db, kept!.sha256!)).equals(bytes)).toBe(true);
  });

  it('waits, with nothing brought and nothing lost, when its migrations do not make the schema it holds', async () => {
    const s = await stand({ mac: mac => mac.exec(`ALTER TABLE teams ADD COLUMN nickname text`) });
    await s.look();
    expect(await s.merge()).toMatchObject({ status: 'pending', error: 'The two databases are of different versions.' });
    expect(await s.departmentsOf()).toEqual(['DEV']);
    expect(s.benches.made.every(bench => bench.dropped)).toBe(true);
  });

  it.each([
    ['the server lacks room for it', { diskFree: GIB }, /disk free/],
    ['the server said how much room it has longer ago than counts', { reportedAgoMs: REPORT_FRESH_MS + 1 }, /not known/],
  ])('makes no working copy while %s, and says so', async (_when, over, said) => {
    const s = await stand(over);
    await s.look();
    const merge = await s.merge();
    expect(merge.status).toBe('pending');
    expect(merge.error).toMatch(said);
    expect(s.benches.made).toEqual([]);
  });
});

describe("the working copies on the leader's own Postgres", () => {
  it('are made under the name of their merge, in place of one left of it, and only they are swept', async () => {
    const client = await freshPglite();
    onTestFinished(() => client.close());
    const db = drizzle(client) as unknown as Db;
    const benches = postgresWorkbenches(db, loadConfig({ HORNHOOF_SECRET: TEST_SECRET, DATABASE_URL: 'postgresql://localhost/hornhoof' }));
    const there = async () => (await client.query<{ name: string }>("SELECT datname AS name FROM pg_database WHERE datname LIKE 'hornhoof_merge_%' ORDER BY datname")).rows.map(row => row.name);
    const merge = randomUUID();
    const own = `hornhoof_merge_${merge.replaceAll('-', '')}`;
    await benches.make(merge);
    const again = await benches.make(merge);
    expect(await there()).toEqual([own]);
    await again.drop();
    expect(await there()).toEqual([]);
    await benches.make(merge);
    /* A database whose name no working copy has is not one, whatever it begins with. */
    await client.exec('CREATE DATABASE hornhoof_merge_by_hand');
    await benches.sweep();
    expect(await there()).toEqual(['hornhoof_merge_by_hand']);
    await expect(benches.make('by-hand')).rejects.toThrow('This is not a working copy of a merge.');
    await expect(postgresWorkbenches(db, loadConfig({ HORNHOOF_SECRET: TEST_SECRET })).make(merge)).rejects.toThrow('no database address');
  });
});
