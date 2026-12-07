import { expect, it } from 'vitest';
import { randomBytes } from 'node:crypto';
import pg from 'pg';
import { formerAgentRole, HIDDEN, openAgentSql, readerRole, SECRET, type AgentSql, type SqlMode } from '../../src/db/agent-sql.js';
import { LEASE_REFUSED } from '../../src/db/net.js';
import { agents, companies, people } from '../../src/db/schema.js';
import { privatePostgres } from './helpers.js';

/* Secret columns a migration dropped, which no one can read any more: attachments.bytes went to the file store (0167). */
const DROPPED = new Set(['attachments.bytes']);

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
  /* A single machine, whose app is not fenced, makes no login for the orchestrator. */
  expect((await fixture.admin.query('SELECT 1 FROM pg_roles WHERE rolname = $1', [`${fixture.name}_orchestrator`])).rows).toEqual([]);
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
   the lease. Its sessions keep the app's name, by which the keeper ends them when the lease goes. */
it('signs the orchestrator in under a login of its own where the app is fenced, which nothing its text sets takes past the fence', async () => {
  const fixture = await privatePostgres();
  const app = decodeURIComponent(new URL(fixture.url).username);
  const login = `${fixture.name}_orchestrator`;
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
  /* Without the lease nothing commits, whatever the text sets for itself first. */
  await fixture.admin.query("UPDATE net_local.lease SET until = '-infinity'");
  for (const setting of ['SET LOCAL hornhoof.fenced = off', 'RESET hornhoof.fenced', "SET hornhoof.fenced = ''", "SET LOCAL application_name = 'role fixture'"]) {
    await expect(sql.run(`${setting}; UPDATE companies SET name = 'Unleased write'`, 'write'), setting).rejects.toMatchObject({ code: LEASE_REFUSED });
  }
  await expect(sql.run("SET LOCAL session_replication_role = replica; UPDATE companies SET name = 'Unleased write'", 'write')).rejects.toMatchObject({ code: '42501' });
  expect((await fixture.admin.query('SELECT name FROM companies')).rows).toEqual([{ name: 'Role fixture' }]);
  /* Last, as a cluster that trusts its socket, as the machine's warm one does, lets any password in. */
  await rejectsWrongPassword(fixture.url, login);
});
