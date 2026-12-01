import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { sql } from 'drizzle-orm';
import { drizzle } from 'drizzle-orm/pglite';
import { expect, it, onTestFinished } from 'vitest';
import { MIGRATIONS } from '../src/db/client.js';
import { freshPglite } from './helpers-db.js';
import { migrationsBefore, migrationsCut } from './migrations-before.js';
import { migrate } from './migrations-fixture.js';

const patch = '0175_subscription_turn_limit';
const lastBeforePatch = '0167_file_store';
const numberOf = (tag: string) => Number(tag.slice(0, 4));

it('keeps the subscription setting and applies each migration once when a patched 0.44 database upgrades', async () => {
  const journal = JSON.parse(await readFile(join(MIGRATIONS, 'meta/_journal.json'), 'utf8')) as { entries: { tag: string; when: number }[] };
  const patchEntry = journal.entries.find(entry => entry.tag === patch);
  expect(patchEntry).toBeDefined();
  const intermediate = journal.entries.filter(entry => numberOf(entry.tag) > 167 && numberOf(entry.tag) < 175);
  // These migrations first reached a patched database with turn 45. The patch retains its original timestamp and SQL.
  expect(intermediate.map(entry => entry.tag)).toEqual([
    '0168_file_network', '0169_run_files', '0170_file_store_area', '0171_file_store_backup', '0172_hot_query_indexes',
  ]);

  const client = await freshPglite();
  onTestFinished(() => client.close());
  const db = drizzle(client);
  const before = await migrationsCut('hh-before-turn-limit-', entries => entries.slice(0, entries.findIndex(entry => entry.tag === lastBeforePatch) + 1));
  await migrate(db, { migrationsFolder: before });
  await client.exec(`
    insert into companies (id, name) values ('00000000-0000-4000-8000-000000000101', 'Retained company');
    insert into people (id, company_id, name, email, status, scope_kind)
      values ('00000000-0000-4000-8000-000000000102', '00000000-0000-4000-8000-000000000101', 'Plan owner', 'owner@example.com', 'active', 'company');
    insert into subscriptions (company_id, provider, kind, label, owner_person_id, status)
      values ('00000000-0000-4000-8000-000000000101', 'codex', 'personal', 'Retained plan', '00000000-0000-4000-8000-000000000102', 'ready');
  `);
  const patched = await migrationsCut('hh-with-turn-limit-', entries => entries.filter(entry => numberOf(entry.tag) <= 167 || entry.tag === patch));
  await migrate(db, { migrationsFolder: patched });
  expect((await db.execute(sql`select turn_limit from subscriptions where label = 'Retained plan'`)).rows).toEqual([{ turn_limit: 4 }]);
  await db.execute(sql`update subscriptions set turn_limit = 5 where label = 'Retained plan'`);

  const records = async () => (await db.execute<{ id: number; hash: string; created_at: string }>(
    sql`select id, hash, created_at from drizzle.__drizzle_migrations order by id`,
  )).rows;
  const beforeTakeIn = await records();
  expect(beforeTakeIn.filter(row => Number(row.created_at) === patchEntry!.when)).toHaveLength(1);
  const limit = async () => (await db.execute(sql`select turn_limit from subscriptions where label = 'Retained plan'`)).rows;
  await migrate(db, { migrationsFolder: await migrationsBefore('department_turn_limit') });
  expect(await limit()).toEqual([{ turn_limit: 5 }]);
  const config = { migrationsFolder: MIGRATIONS };
  await migrate(db, config);
  const afterTakeIn = await records();
  expect(afterTakeIn).toEqual(expect.arrayContaining(beforeTakeIn));
  expect(afterTakeIn.map(row => Number(row.created_at)).sort()).toEqual(journal.entries.map(entry => entry.when).sort());
  /* Since the limit counts each department apart, every plan starts again at 4. */
  expect(await limit()).toEqual([{ turn_limit: 4 }]);
  await migrate(db, config);
  expect(await records()).toEqual(afterTakeIn);
});
