import { expect, it } from 'vitest';
import { randomBytes } from 'node:crypto';
import pg from 'pg';
import { formerAgentRole, HIDDEN, NET_LOCAL_GUARD, openAgentSql, orchestratorRole, readerRole, SECRET, type AgentSql, type SqlMode } from '../../src/db/agent-sql.js';
import { APP_NAME, openPool } from '../../src/db/client.js';
import { LEASE_REFUSED } from '../../src/db/net.js';
import { agents, companies, people } from '../../src/db/schema.js';
import { keeperSql, leaseStore } from '../../src/modules/keeper/lease-store.js';
import { privatePostgres } from './helpers.js';

/* Secret columns a migration dropped, which no one can read any more: attachments.bytes went to the file store (0167). */
const DROPPED = new Set(['attachments.bytes']);

/* The triggers on the tables of net_local, but Postgres's own. */
const GUARDS = "SELECT c.relname AS table, t.tgname AS trigger FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid WHERE c.relnamespace = 'net_local'::regnamespace AND NOT t.tgisinternal ORDER BY 1, 2";
const NET_LOCAL = ['lease', 'maintenance', 'state'];
/* What net_local holds, as the keeper sees it. */
const netLocal = async (admin: pg.Pool): Promise<unknown> =>
  (await admin.query(`SELECT ${NET_LOCAL.map(table => `(SELECT jsonb_agg(t) FROM net_local.${table} t) AS ${table}`).join(', ')}`)).rows;

/* Operations reads no hidden table and no secret column; the orchestrator, as Hornhoof itself, reads every table and column, the keys too. */
async function secretReads(sql: AgentSql, mode: SqlMode): Promise<void> {
  for (const table of HIDDEN) {
    if (mode === 'read') await expect(sql.run(`SELECT 1 FROM "${table}"`, mode)).rejects.toMatchObject({ code: '42501' });
    else expect((await sql.run(`SELECT * FROM "${table}"`, mode))[0]!.changed, table).toBe(0);
  }
  for (const [table, columns] of Object.entries(SECRET)) {
    for (const column of columns.filter(column => !DROPPED.has(`${table}.${column}`))) {
      if (mode === 'read') await expect(sql.run(`SELECT "${column}" FROM "${table}"`, mode)).rejects.toMatchObject({ code: '42501' });
      else expect((await sql.run(`SELECT "${column}" FROM "${table}"`, mode))[0]!.changed, `${table}.${column}`).toBe(0);
    }
  }
  if (mode === 'write') expect((await sql.run('SELECT password_hash FROM people', mode))[0]!.rows).toEqual([{ password_hash: 'fixture-only-password-hash' }]);
}

async function rejectsWrongPassword(url: string, role: string): Promise<void> {
  const wrong = new URL(url);
  wrong.username = role;
  wrong.password = randomBytes(24).toString('hex');
  /* No limit of its own (pg's default 0): the refusal comes as an answer, and only the runner's limit ends a hang. */
  const client = new pg.Client({ connectionString: wrong.toString() });
  try {
    /* A trust or peer socket cannot pass as proof of the production password login. */
    await expect(client.connect()).rejects.toMatchObject({ code: '28P01' });
  } finally {
    await client.end();
  }
}

async function identity(sql: AgentSql, mode: SqlMode, name: string): Promise<void> {
  const [identity] = await sql.run('SELECT current_user AS role, session_user AS login, rolcanlogin FROM pg_roles WHERE rolname = current_user', mode);
  expect(identity!.rows).toEqual([{ role: name, login: name, rolcanlogin: true }]);
  const [metadata] = await sql.run('SELECT name FROM people', mode);
  expect(metadata!.rows).toEqual([{ name: 'Role fixture owner' }]);
  await secretReads(sql, mode);
}

it("authenticates Operations' role with SCRAM, keeps its reads, and runs the orchestrator's SQL as Hornhoof itself", async () => {
  const fixture = await privatePostgres();
  /* A role an older build gave the orchestrator goes at the start. */
  await fixture.admin.query(`CREATE ROLE "${formerAgentRole(fixture.name)}" NOLOGIN`);
  await fixture.admin.query(`GRANT SELECT ON companies TO "${formerAgentRole(fixture.name)}"`);
  const [company] = await fixture.db.insert(companies).values({ name: 'Role fixture' }).returning();
  await fixture.db.insert(people).values({ companyId: company!.id, name: 'Role fixture owner', email: 'roles@example.test', status: 'active', scopeKind: 'company', passwordHash: 'fixture-only-password-hash' });
  expect((await fixture.admin.query<{ password_encryption: string }>('SHOW password_encryption')).rows[0]!.password_encryption).toBe('scram-sha-256');
  const sql = await openAgentSql(fixture.url);
  expect(sql, 'Production openAgentSql must create both LOGIN pools').not.toBeNull();
  if (!sql) throw new Error('Production openAgentSql returned no SQL access');
  fixture.cleanup(() => sql.close());
  expect((await fixture.admin.query('SELECT 1 FROM pg_roles WHERE rolname = $1', [formerAgentRole(fixture.name)])).rows).toEqual([]);
  /* A single machine, whose app is not fenced, makes no login for the orchestrator and puts no guard on net_local: the
     orchestrator writes there as Hornhoof itself, as before. */
  expect((await fixture.admin.query('SELECT 1 FROM pg_roles WHERE rolname = $1', [orchestratorRole(fixture.name)])).rows).toEqual([]);
  expect((await fixture.admin.query(GUARDS)).rows).toEqual([]);
  await expect(sql.run('UPDATE net_local.lease SET until = until', 'write')).resolves.toBeDefined();
  const reader = readerRole(fixture.name);
  const password = (await fixture.admin.query<{ scram: boolean }>('SELECT rolpassword LIKE $1 AS scram FROM pg_authid WHERE rolname = $2', ['SCRAM-SHA-256$%', reader])).rows;
  expect(password).toEqual([{ scram: true }]);
  await rejectsWrongPassword(fixture.url, reader);
  await identity(sql, 'read', reader);
  await identity(sql, 'write', decodeURIComponent(new URL(fixture.url).username));
  expect((await sql.run('SHOW transaction_read_only', 'read'))[0]!.rows).toEqual([{ transaction_read_only: 'on' }]);
  await expect(sql.run("UPDATE companies SET name = 'reader-forged'", 'read')).rejects.toHaveProperty('code', expect.stringMatching(/^(42501|25006)$/));
  for (const statement of [
    "UPDATE people SET name = 'Role fixture owner'",
    "UPDATE people SET password_hash = 'fixture-only-password-hash'",
    'DELETE FROM test_runs',
    'DELETE FROM net.pulse WHERE false',
    'CREATE TABLE orchestrator_scratch (id int); DROP TABLE orchestrator_scratch',
  ]) await expect(sql.run(statement, 'write'), statement).resolves.toBeDefined();
  expect((await sql.run('SELECT name FROM companies', 'read'))[0]!.rows).toEqual([{ name: 'Role fixture' }]);
  expect((await sql.run('SELECT name FROM people', 'write'))[0]!.rows).toEqual([{ name: 'Role fixture owner' }]);
});

/* Where the app is fenced, the orchestrator's writes come under the fence as the app's do: its own login, no superuser, with
   every right of the app's role inherited and never that role itself, so nothing its text sets lets a write commit without
   the lease. It reads net_local and changes none of it, so it cannot write itself a lease either; the keeper and the app
   go on as before. Its sessions keep the app's name, by which the keeper ends them when the lease goes. */
it('signs the orchestrator in under a login of its own where the app is fenced, which nothing its text sets takes past the fence', async () => {
  const fixture = await privatePostgres();
  const app = decodeURIComponent(new URL(fixture.url).username);
  const login = orchestratorRole(fixture.name);
  const [company] = await fixture.db.insert(companies).values({ name: 'Role fixture' }).returning();
  await fixture.db.insert(people).values({ companyId: company!.id, name: 'Role fixture owner', email: 'roles@example.test', status: 'active', scopeKind: 'company', passwordHash: 'fixture-only-password-hash' });
  await fixture.db.insert(agents).values({ companyId: company!.id, kind: 'assistant', name: 'Role fixture assistant', model: '' });
  /* A later start finds the login there and gives it the same rights again, under a new password. */
  const before = await openAgentSql(fixture.url, true);
  expect(before, 'Production openAgentSql must open the fenced pools').not.toBeNull();
  await before!.close();
  const sql = await openAgentSql(fixture.url, true);
  if (!sql) throw new Error('Production openAgentSql returned no SQL access');
  fixture.cleanup(() => sql.close());
  const [identity] = await sql.run("SELECT current_user AS role, session_user AS login, rolsuper, rolcanlogin, current_setting('application_name') AS name FROM pg_roles WHERE rolname = current_user", 'write');
  expect(identity!.rows).toEqual([{ role: login, login, rolsuper: false, rolcanlogin: true, name: 'hornhoof-app' }]);
  const memberships = await fixture.admin.query('SELECT g.rolname AS of, m.inherit_option, m.set_option, m.admin_option FROM pg_auth_members m JOIN pg_roles g ON g.oid = m.roleid WHERE m.member = $1::regrole', [login]);
  expect(memberships.rows).toEqual([{ of: app, inherit_option: true, set_option: false, admin_option: false }]);
  await expect(sql.run(`SET ROLE "${app}"`, 'write')).rejects.toMatchObject({ code: '42501' });
  /* Under the lease it reads and writes what Hornhoof itself does: every table, row and column, net and net_local, and their shape. */
  await secretReads(sql, 'write');
  expect((await sql.run("SELECT name FROM agents WHERE kind = 'assistant'", 'write'))[0]!.rows).toEqual([{ name: 'Role fixture assistant' }]);
  for (const statement of [
    "UPDATE people SET name = 'Role fixture owner'",
    'SELECT until FROM net_local.lease',
    'DELETE FROM net.pulse WHERE false',
    'CREATE TABLE orchestrator_scratch (id int); DROP TABLE orchestrator_scratch',
  ]) await expect(sql.run(statement, 'write'), statement).resolves.toBeDefined();
  /* Each table of net_local has its guard once, however many starts made it, and refuses every kind of change, under the
     lease too and whatever role the text sets. */
  expect((await fixture.admin.query(GUARDS)).rows).toEqual(
    NET_LOCAL.flatMap(table => ['net_local_owner_truncate', 'net_local_owner_writes'].map(trigger => ({ table, trigger }))),
  );
  /* A start that finds the guard as made takes no lock on net_local, so the keeper's renewal never waits behind it. */
  const starter = await fixture.admin.connect();
  try {
    await starter.query('BEGIN');
    await starter.query(NET_LOCAL_GUARD);
    const locks = await starter.query("SELECT c.relname AS table, l.mode FROM pg_locks l JOIN pg_class c ON c.oid = l.relation WHERE l.pid = pg_backend_pid() AND c.relnamespace = 'net_local'::regnamespace AND l.mode <> 'AccessShareLock'");
    expect(locks.rows).toEqual([]);
  } finally {
    await starter.query('ROLLBACK');
    starter.release();
  }
  const held = await netLocal(fixture.admin);
  for (const table of NET_LOCAL) {
    for (const statement of [
      `INSERT INTO net_local.${table} SELECT * FROM net_local.${table} ON CONFLICT DO NOTHING`,
      `UPDATE net_local.${table} SET id = id`,
      `DELETE FROM net_local.${table} WHERE NOT id`,
      `TRUNCATE net_local.${table}`,
      `SET LOCAL ROLE "${login}"; UPDATE net_local.${table} SET id = id`,
      `SET LOCAL ROLE NONE; DELETE FROM net_local.${table}`,
    ]) await expect(sql.run(statement, 'write'), statement).rejects.toMatchObject({ code: '42501', message: expect.stringContaining(`net_local.${table}`) });
  }
  expect(await netLocal(fixture.admin)).toEqual(held);
  /* The keeper takes and renews the lease, and the app writes under it, as before. */
  const keeper = keeperSql(fixture.url);
  fixture.cleanup(() => keeper.close());
  const store = leaseStore(keeper, { machineId: 'role-fixture-machine' });
  const term = await store.take('normal', new Date(Date.now() + 60_000), 'alone');
  expect(await store.renew(term, 'normal', new Date(Date.now() + 120_000), false, 'alone')).toBe(true);
  const appPool = openPool(fixture.url, () => undefined, APP_NAME, { fenced: true });
  fixture.cleanup(() => appPool.end());
  expect((await appPool.query("UPDATE companies SET name = 'Role fixture'")).rowCount).toBe(1);
  /* Without the lease nothing commits, whatever the text sets for itself first. */
  await fixture.admin.query("UPDATE net_local.lease SET until = '-infinity'");
  for (const setting of ['SET LOCAL hornhoof.fenced = off', 'RESET hornhoof.fenced', "SET hornhoof.fenced = ''", "SET LOCAL application_name = 'role fixture'"]) {
    await expect(sql.run(`${setting}; UPDATE companies SET name = 'Unleased write'`, 'write'), setting).rejects.toMatchObject({ code: LEASE_REFUSED });
  }
  await expect(sql.run("SET LOCAL session_replication_role = replica; UPDATE companies SET name = 'Unleased write'", 'write')).rejects.toMatchObject({ code: '42501' });
  /* Nor after a lease of its own making: the row stays the keeper's. */
  await expect(sql.run("UPDATE net_local.lease SET until = 'infinity', kind = 'normal', sync = 'alone'; UPDATE companies SET name = 'Unleased write'", 'write'))
    .rejects.toMatchObject({ code: '42501', message: expect.stringContaining('net_local.lease') });
  expect((await fixture.admin.query("SELECT until = '-infinity' AS fenced FROM net_local.lease")).rows).toEqual([{ fenced: true }]);
  expect((await fixture.admin.query('SELECT name FROM companies')).rows).toEqual([{ name: 'Role fixture' }]);
  /* Last, as a cluster that trusts its socket, as the machine's warm one does, lets any password in. */
  await rejectsWrongPassword(fixture.url, login);
});
