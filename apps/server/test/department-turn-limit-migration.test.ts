import { drizzle } from 'drizzle-orm/pglite';
import { migrate } from 'drizzle-orm/pglite/migrator';
import { expect, it, onTestFinished } from 'vitest';
import { freshPglite, ownDatabases } from './helpers-db.js';
import { migrationsBefore, migrationsThrough } from './migrations-before.js';

ownDatabases();

const COMPANY = '00000000-0000-4000-8000-000000000e01';
const OWNER = '00000000-0000-4000-8000-000000000e02';

/* A database just before the migration with three plans at 1, 5 and, where the range was widened by hand, 12 turns. */
async function before(widened: boolean) {
  const client = await freshPglite();
  onTestFinished(() => client.close());
  await migrate(drizzle(client), { migrationsFolder: await migrationsBefore('department_turn_limit') });
  if (widened) {
    await client.exec(`
      ALTER TABLE subscriptions DROP CONSTRAINT subscriptions_turn_limit_range;
      ALTER TABLE subscriptions ADD CONSTRAINT subscriptions_turn_limit_range CHECK (turn_limit between 1 and 16);
    `);
  }
  await client.exec(`
    INSERT INTO companies (id, name) VALUES ('${COMPANY}', 'Company');
    INSERT INTO people (id, company_id, name, email, status, scope_kind)
      VALUES ('${OWNER}', '${COMPANY}', 'Plan owner', 'owner@example.com', 'active', 'company');
    INSERT INTO subscriptions (company_id, provider, kind, label, owner_person_id, status, turn_limit) VALUES
      ('${COMPANY}', 'codex', 'personal', 'One', '${OWNER}', 'ready', 1),
      ('${COMPANY}', 'claude', 'personal', 'Five', '${OWNER}', 'ready', 5)
      ${widened ? `, ('${COMPANY}', 'claude', 'personal', 'Twelve', '${OWNER}', 'ready', 12)` : ''};
  `);
  await migrate(drizzle(client), { migrationsFolder: await migrationsThrough('department_turn_limit') });
  return client;
}

for (const widened of [false, true]) {
  it(`gives every plan 4 turns for each department and keeps the range at 1..5, from a range of 1..${widened ? 16 : 5}`, async () => {
    const client = await before(widened);
    const { rows } = await client.query<{ label: string; turn_limit: number }>('SELECT label, turn_limit FROM subscriptions ORDER BY label');
    expect(rows).toEqual((widened ? ['Five', 'One', 'Twelve'] : ['Five', 'One']).map(label => ({ label, turn_limit: 4 })));
    await expect(client.exec(`UPDATE subscriptions SET turn_limit = 6 WHERE label = 'One'`)).rejects.toThrow(/subscriptions_turn_limit_range/);
    await expect(client.exec(`UPDATE subscriptions SET turn_limit = 0 WHERE label = 'One'`)).rejects.toThrow(/subscriptions_turn_limit_range/);
    await client.exec(`UPDATE subscriptions SET turn_limit = 5 WHERE label = 'One'`);
  });
}
