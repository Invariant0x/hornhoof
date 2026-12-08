import { drizzle } from 'drizzle-orm/pglite';
import { migrate } from 'drizzle-orm/pglite/migrator';
import { describe, expect, it, onTestFinished } from 'vitest';
import { freshPglite, ownDatabases } from './helpers-db.js';
import { migrationsBefore, migrationsThrough } from './migrations-before.js';

ownDatabases();

const COMPANY = '00000000-0000-4000-8000-000000214901';
const OWNER = '00000000-0000-4000-8000-000000214902';
const PLAN = '00000000-0000-4000-8000-000000214903';
const MACHINE = '00000000-0000-4000-8000-000000214904';
const NODE = '00000000-0000-4000-8000-000000214905';
const LIMITS = '{"status":"rejected","windows":[{"name":"five_hour","utilization":1,"resetsAt":"2099-01-01T05:00:00.000Z"}]}';
const ACCOUNT = '{"email":"plan@example.test","tier":"plus"}';

/* A database of the build before the migration with a Codex plan whose limits a refusal filled, and its node. Synthetic
   names and addresses. */
async function before() {
  const client = await freshPglite();
  onTestFinished(() => client.close());
  await migrate(drizzle(client), { migrationsFolder: await migrationsBefore('account_limits') });
  await client.exec(`
    INSERT INTO companies (id, name) VALUES ('${COMPANY}', 'Company');
    INSERT INTO people (id, company_id, name, email, status, scope_kind) VALUES ('${OWNER}', '${COMPANY}', 'Plan owner', 'owner@example.test', 'active', 'company');
    INSERT INTO subscriptions (id, company_id, provider, kind, label, owner_person_id, status, limits, limits_updated_at)
      VALUES ('${PLAN}', '${COMPANY}', 'codex', 'personal', 'Codex', '${OWNER}', 'ready', '${LIMITS}', '2099-01-01T00:00:00Z');
    INSERT INTO machines (id, company_id, person_id, machine_key, hostname) VALUES ('${MACHINE}', '${COMPANY}', '${OWNER}', 'machine-key-2149', 'twin-box');
    INSERT INTO nodes (id, company_id, machine_id, subscription_id, key_hash, status, version, account)
      VALUES ('${NODE}', '${COMPANY}', '${MACHINE}', '${PLAN}', 'node-key-2149', 'ready', '0.46.4', '${ACCOUNT}');
  `);
  await migrate(drizzle(client), { migrationsFolder: await migrationsThrough('account_limits') });
  return client;
}

/* #2149 and note #86: the migration only adds, a table of each account's quota and a node's confirmed account, both of
   which may stay empty. A database at the build before keeps its rows, and a build from before it, v0.44.0 to 0.46.4,
   which names only the columns it knows, still reads and writes its plans and nodes on a database that has it. */
describe('the quota of each account of a plan (#2149)', () => {
  it('keeps the plans and nodes of a database before it, with no account confirmed and no quota of an account yet', async () => {
    const client = await before();
    const plan = await client.query<{ limits: unknown }>(`SELECT limits FROM subscriptions WHERE id = '${PLAN}'`);
    expect(plan.rows).toEqual([{ limits: JSON.parse(LIMITS) }]);
    const node = await client.query<{ account: unknown; account_key: string | null }>(`SELECT account, account_key FROM nodes WHERE id = '${NODE}'`);
    expect(node.rows).toEqual([{ account: JSON.parse(ACCOUNT), account_key: null }]);
    expect((await client.query('SELECT * FROM plan_account_limits')).rows).toEqual([]);
  });

  it('lets a build from before it write and read its plans and nodes as before', async () => {
    const client = await before();
    /* What an older build does with them, by the columns it names. */
    await client.exec(`
      INSERT INTO nodes (company_id, machine_id, subscription_id, key_hash, status, version, account)
        VALUES ('${COMPANY}', '${MACHINE}', NULL, 'older-build-node', 'needs_login', '0.44.0', NULL);
      UPDATE nodes SET status = 'ready', last_seen_at = now(), account = '${ACCOUNT}' WHERE key_hash = 'older-build-node';
      UPDATE subscriptions SET limits = '{"status":"allowed","windows":[]}', limits_updated_at = now() WHERE id = '${PLAN}';
    `);
    const nodes = await client.query<{ key_hash: string; status: string; account_key: string | null }>(`SELECT key_hash, status, account_key FROM nodes ORDER BY key_hash`);
    expect(nodes.rows).toEqual([
      { key_hash: 'node-key-2149', status: 'ready', account_key: null },
      { key_hash: 'older-build-node', status: 'ready', account_key: null },
    ]);
    const plan = await client.query<{ status: string }>(`SELECT limits->>'status' AS status FROM subscriptions WHERE id = '${PLAN}'`);
    expect(plan.rows).toEqual([{ status: 'allowed' }]);
    /* A node it removes from a plan leaves no quota of an account behind to clean up. */
    await client.exec(`DELETE FROM nodes WHERE key_hash = 'older-build-node'`);
  });

  it('keeps one quota for each account of a plan, only of a plan there is, and applies once', async () => {
    const client = await before();
    const key = 'a1'.repeat(32);
    await client.exec(`INSERT INTO plan_account_limits (company_id, subscription_id, account_key, limits) VALUES ('${COMPANY}', '${PLAN}', '${key}', '${LIMITS}')`);
    await expect(client.exec(`INSERT INTO plan_account_limits (company_id, subscription_id, account_key) VALUES ('${COMPANY}', '${PLAN}', '${key}')`)).rejects.toThrow(/plan_account_limits_key/);
    await expect(client.exec(`INSERT INTO plan_account_limits (company_id, subscription_id, account_key) VALUES ('${COMPANY}', '00000000-0000-4000-8000-000000214999', 'node:${NODE}')`)).rejects.toThrow(/plan_account_limits_subscription_id_subscriptions_id_fk/);
    await migrate(drizzle(client), { migrationsFolder: await migrationsThrough('account_limits') });
    expect((await client.query('SELECT account_key FROM plan_account_limits')).rows).toEqual([{ account_key: key }]);
  });
});
