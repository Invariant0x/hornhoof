import { expect, it } from 'vitest';
import { randomBytes } from 'node:crypto';
import pg from 'pg';
import { formerAgentRole, HIDDEN, NET_LOCAL_GUARD, openAgentSql, orchestratorGrantsFor, orchestratorRole, readerRole, SECRET, type AgentSql, type SqlMode } from '../../src/db/agent-sql.js';
import { APP_NAME, openPool } from '../../src/db/client.js';
import { AFTER_MIGRATIONS, LEASE_REFUSED } from '../../src/db/net.js';
import { OWN_TRANSACTION } from '../../src/db/sql-check.js';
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
    /* Unfenced, the text's own transaction statements go to Postgres as before, which only warns of a BEGIN inside one. */
    'BEGIN; UPDATE companies SET name = name',
  ]) await expect(sql.run(statement, 'write'), statement).resolves.toBeDefined();
  expect((await sql.run('SELECT name FROM companies', 'read'))[0]!.rows).toEqual([{ name: 'Role fixture' }]);
  expect((await sql.run('SELECT name FROM people', 'write'))[0]!.rows).toEqual([{ name: 'Role fixture owner' }]);
});

/* Each kind of change to a table of net_local, also under a role the text sets. */
const netLocalWrites = (table: string, login: string): string[] => [
  `INSERT INTO net_local.${table} SELECT * FROM net_local.${table} ON CONFLICT DO NOTHING`,
  `UPDATE net_local.${table} SET id = id`,
  `DELETE FROM net_local.${table} WHERE NOT id`,
  `TRUNCATE net_local.${table}`,
  `SET LOCAL ROLE "${login}"; UPDATE net_local.${table} SET id = id`,
  `SET LOCAL ROLE NONE; DELETE FROM net_local.${table}`,
];

/* Where the app is fenced, the orchestrator's writes come under the fence as the app's do: a plain login of its own, no
   superuser, a member of no role and the owner of nothing, with the rights it needs given to it directly, so nothing its text
   sets, drops or replaces lets a write commit without the lease. It reads net_local and changes none of it, so it cannot
   write itself a lease either, and it changes no table's shape; the keeper and the app go on as before. Its sessions keep
   the app's name, by which the keeper ends them when the lease goes. */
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
  /* What an earlier build left the login: a membership of the app's role, a table of its own and a right to write the lease.
     The next start takes all of them. */
  await fixture.admin.query(`GRANT "${app}" TO "${login}" WITH INHERIT TRUE, SET FALSE`);
  await fixture.admin.query(`CREATE TABLE orchestrator_left (id int); ALTER TABLE orchestrator_left OWNER TO "${login}"`);
  await fixture.admin.query(`GRANT UPDATE ON net_local.lease TO "${login}"`);
  const sql = await openAgentSql(fixture.url, true);
  if (!sql) throw new Error('Production openAgentSql returned no SQL access');
  fixture.cleanup(() => sql.close());
  const [identity] = await sql.run("SELECT current_user AS role, session_user AS login, rolsuper, rolcanlogin, current_setting('application_name') AS name FROM pg_roles WHERE rolname = current_user", 'write');
  expect(identity!.rows).toEqual([{ role: login, login, rolsuper: false, rolcanlogin: true, name: 'hornhoof-app' }]);
  const attributes = await fixture.admin.query('SELECT rolsuper, rolcreatedb, rolcreaterole, rolreplication, rolbypassrls FROM pg_roles WHERE rolname = $1', [login]);
  expect(attributes.rows).toEqual([{ rolsuper: false, rolcreatedb: false, rolcreaterole: false, rolreplication: false, rolbypassrls: true }]);
  expect((await fixture.admin.query('SELECT roleid::regrole::text AS of FROM pg_auth_members WHERE member = $1::regrole', [login])).rows).toEqual([]);
  expect((await fixture.admin.query("SELECT count(*)::int AS owned FROM pg_shdepend WHERE refobjid = $1::regrole AND deptype = 'o'", [login])).rows).toEqual([{ owned: 0 }]);
  expect((await fixture.admin.query("SELECT tableowner FROM pg_tables WHERE tablename = 'orchestrator_left'")).rows).toEqual([{ tableowner: app }]);
  await expect(sql.run(`SET ROLE "${app}"`, 'write')).rejects.toMatchObject({ code: '42501' });
  /* Under the lease it reads what Hornhoof itself does, every table, row and column, net, net_local and the migrations, and
     adds, changes and removes rows of public and net. */
  await secretReads(sql, 'write');
  expect((await sql.run("SELECT name FROM agents WHERE kind = 'assistant'", 'write'))[0]!.rows).toEqual([{ name: 'Role fixture assistant' }]);
  for (const statement of [
    "UPDATE people SET name = 'Role fixture owner'",
    'SELECT until FROM net_local.lease',
    'SELECT count(*) FROM drizzle.__drizzle_migrations',
    'DELETE FROM net.pulse WHERE false',
    "SELECT nextval(pg_get_serial_sequence('goal_events', 'id'))",
  ]) await expect(sql.run(statement, 'write'), statement).resolves.toBeDefined();
  const rows = await sql.run("INSERT INTO people (company_id, name, email, status, scope_kind) SELECT id, 'Orchestrator row', 'orchestrator-row@example.test', 'invited', 'company' FROM companies; UPDATE people SET name = 'Orchestrator row, renamed' WHERE name = 'Orchestrator row'; DELETE FROM people WHERE name = 'Orchestrator row, renamed'", 'write');
  expect(rows.map(row => row.changed)).toEqual([1, 1, 1]);
  /* It changes no table's shape and empties none, as an emptied table writes no journal row for the copies, and makes
     nothing: Postgres refuses each as a right it does not hold. */
  for (const statement of [
    'TRUNCATE companies',
    'TRUNCATE net.pulse',
    'ALTER TABLE companies ADD COLUMN orchestrator_scratch int',
    'DROP TABLE test_runs',
    'CREATE TABLE orchestrator_scratch (id int)',
    'CREATE INDEX orchestrator_scratch ON companies (name)',
    "CREATE FUNCTION public.orchestrator_scratch() RETURNS int LANGUAGE sql AS 'SELECT 1'",
    'CREATE SCHEMA orchestrator_scratch',
  ]) await expect(sql.run(statement, 'write'), statement).rejects.toMatchObject({ code: '42501', message: expect.stringMatching(/^(permission denied for|must be owner of) /) });
  /* Each table of net_local has its guard once, however many starts made it, and refuses every kind of change, under the
     lease too and whatever role the text sets. */
  expect((await fixture.admin.query(GUARDS)).rows).toEqual(
    NET_LOCAL.flatMap(table => ['net_local_owner_truncate', 'net_local_owner_writes'].map(trigger => ({ table, trigger }))),
  );
  /* A start that finds the guard as made, and gives the login its rights again, takes no lock on net_local, so the keeper's
     renewal never waits behind it. */
  const starter = await fixture.admin.connect();
  try {
    await starter.query('BEGIN');
    await starter.query(NET_LOCAL_GUARD);
    await starter.query(orchestratorGrantsFor(login));
    const locks = await starter.query("SELECT c.relname AS table, l.mode FROM pg_locks l JOIN pg_class c ON c.oid = l.relation WHERE l.pid = pg_backend_pid() AND c.relnamespace = 'net_local'::regnamespace AND l.mode <> 'AccessShareLock'");
    expect(locks.rows).toEqual([]);
  } finally {
    await starter.query('ROLLBACK');
    starter.release();
  }
  const held = await netLocal(fixture.admin);
  for (const table of NET_LOCAL) {
    for (const statement of netLocalWrites(table, login)) {
      await expect(sql.run(statement, 'write'), statement).rejects.toMatchObject({ code: '42501', message: expect.stringContaining(`permission denied for table ${table}`) });
    }
  }
  /* Were a right to write net_local ever given to it, the guard of each table would still refuse. */
  await fixture.admin.query(`GRANT INSERT, UPDATE, DELETE, TRUNCATE ON ALL TABLES IN SCHEMA net_local TO "${login}"`);
  for (const table of NET_LOCAL) {
    for (const statement of netLocalWrites(table, login)) {
      await expect(sql.run(statement, 'write'), statement).rejects.toMatchObject({ code: '42501', message: expect.stringContaining(`net_local.${table}`) });
    }
  }
  await fixture.admin.query(`REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON ALL TABLES IN SCHEMA net_local FROM "${login}"`);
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
  /* Nor does a write commit after the lease ran out because its text moved the fence's check to the statement and then
     ended the transaction by itself, later: only Hornhoof ends it, right after the lease's own check. A savepoint keeps to
     the transaction, and Postgres refuses a COMMIT in a DO block inside the one Hornhoof began. */
  await fixture.admin.query("UPDATE net_local.lease SET until = clock_timestamp() + interval '3 s'");
  for (const late of [
    "SET CONSTRAINTS ALL IMMEDIATE; UPDATE companies SET name = 'Late write'; SELECT pg_sleep(4); COMMIT",
    "ROLLBACK; SET CONSTRAINTS ALL IMMEDIATE; UPDATE companies SET name = 'Late write'; SELECT pg_sleep(4)",
  ]) await expect(sql.run(late, 'write'), late).rejects.toMatchObject({ kind: 'statement', message: OWN_TRANSACTION });
  /* The check moved to the statement alone commits nothing late either: Hornhoof asks the lease again right before its own
     COMMIT, so SET CONSTRAINTS needs no refusal. */
  await fixture.admin.query("UPDATE net_local.lease SET until = clock_timestamp() + interval '3 s'");
  await expect(sql.run("SET CONSTRAINTS ALL IMMEDIATE; UPDATE companies SET name = 'Late write'; SELECT pg_sleep(4)", 'write')).rejects.toMatchObject({ code: LEASE_REFUSED });
  await fixture.admin.query("UPDATE net_local.lease SET until = clock_timestamp() + interval '1 min'");
  await expect(sql.run("SET CONSTRAINTS ALL IMMEDIATE; DO $d$ BEGIN UPDATE companies SET name = 'Late write'; COMMIT; END $d$", 'write')).rejects.toMatchObject({ code: '2D000' });
  const kept = await sql.run("SAVEPOINT kept; UPDATE companies SET name = 'Late write'; ROLLBACK TO SAVEPOINT kept; RELEASE SAVEPOINT kept", 'write');
  expect(kept.map(answer => answer.changed)).toEqual([0, 1, 0, 0]);
  expect((await fixture.admin.query('SELECT name FROM companies')).rows).toEqual([{ name: 'Role fixture' }]);
  /* Without the lease nothing commits, whatever the text sets for itself first. */
  await fixture.admin.query("UPDATE net_local.lease SET until = '-infinity'");
  for (const setting of ['SET LOCAL hornhoof.fenced = off', 'RESET hornhoof.fenced', "SET hornhoof.fenced = ''", "SET LOCAL application_name = 'role fixture'"]) {
    await expect(sql.run(`${setting}; UPDATE companies SET name = 'Unleased write'`, 'write'), setting).rejects.toMatchObject({ code: LEASE_REFUSED });
  }
  await expect(sql.run("SET LOCAL session_replication_role = replica; UPDATE companies SET name = 'Unleased write'", 'write')).rejects.toMatchObject({ code: '42501' });
  /* Nor after a lease of its own making, also with the guard or the fence taken off first or a body of its own put in a
     function of them: it owns none of them and makes no function, so the row stays the keeper's. */
  const ownLease = "UPDATE net_local.lease SET until = 'infinity', kind = 'normal', sync = 'alone'";
  for (const unguard of [
    ownLease,
    `ALTER TABLE net_local.lease DISABLE TRIGGER net_local_owner_writes; ${ownLease}`,
    `DROP TRIGGER net_local_owner_writes ON net_local.lease; ${ownLease}`,
    `CREATE OR REPLACE FUNCTION net_local.owner_writes_only() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN RETURN NULL; END $f$; ${ownLease}`,
    'CREATE OR REPLACE FUNCTION net.assert_lease(margin interval, invocation uuid) RETURNS void LANGUAGE plpgsql AS $f$ BEGIN END $f$',
    'ALTER TABLE net.journal DISABLE TRIGGER net_fence',
    /* Nor the journal of a table it writes, which takes the change to the fence. */
    'ALTER TABLE companies DISABLE TRIGGER USER',
  ]) await expect(sql.run(`${unguard}; UPDATE companies SET name = 'Unleased write'`, 'write'), unguard).rejects.toMatchObject({ code: '42501' });
  /* Nor does it become a superuser through a function that runs as its owner, Hornhoof's role: it replaces none, makes
     none, and calls none of the fence's but the lease's own check. */
  const raise = "EXECUTE format('ALTER ROLE %I SUPERUSER', session_user)";
  for (const escalate of [
    `CREATE OR REPLACE FUNCTION net.write_journal(changed_table text, change text, row_key jsonb, named_columns text[], old_values jsonb) RETURNS void LANGUAGE plpgsql SECURITY DEFINER AS $f$ BEGIN ${raise}; END $f$; SELECT net.write_journal('companies', 'update', '{}', '{}', NULL)`,
    `SELECT net.set_journal_body('journal_companies', $b$BEGIN ${raise}; RETURN NULL; END$b$); UPDATE companies SET name = name`,
    `CREATE FUNCTION public.orchestrator_up() RETURNS void LANGUAGE plpgsql SECURITY DEFINER AS $f$ BEGIN ${raise}; END $f$; SELECT public.orchestrator_up()`,
    "SELECT net.write_journal('companies', 'update', '{}', '{}', NULL)",
  ]) await expect(sql.run(`${escalate}; SET LOCAL hornhoof.fenced = off; UPDATE companies SET name = 'Unleased write'`, 'write'), escalate).rejects.toMatchObject({ code: '42501' });
  expect((await fixture.admin.query('SELECT rolsuper FROM pg_roles WHERE rolname = $1', [login])).rows).toEqual([{ rolsuper: false }]);
  expect((await fixture.admin.query("SELECT until = '-infinity' AS fenced FROM net_local.lease")).rows).toEqual([{ fenced: true }]);
  expect((await fixture.admin.query('SELECT name FROM companies')).rows).toEqual([{ name: 'Role fixture' }]);
  /* Last, as a cluster that trusts its socket to every role lets any password in. */
  await rejectsWrongPassword(fixture.url, login);
});

const wait = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

/* An app that is fenced, with the orchestrator's access and a lease the keeper took, over a database as a start leaves
   it: each table journaled, and every key deferrable. leaseFor leaves the lease that many seconds; seen says what the
   company is called and whether the lease still stands, as the keeper looks right after. */
async function fenced() {
  const fixture = await privatePostgres();
  await fixture.admin.query(AFTER_MIGRATIONS);
  await fixture.db.insert(companies).values({ name: 'Role fixture' });
  const sql = await openAgentSql(fixture.url, true);
  if (!sql) throw new Error('Production openAgentSql returned no SQL access');
  fixture.cleanup(() => sql.close());
  const keeper = keeperSql(fixture.url);
  fixture.cleanup(() => keeper.close());
  const store = leaseStore(keeper, { machineId: 'role-fixture-machine' });
  await store.take('normal', new Date(Date.now() + 60_000), 'alone');
  const leaseFor = (seconds: number) => fixture.admin.query(`UPDATE net_local.lease SET until = clock_timestamp() + interval '${seconds} s'`);
  const seen = async () => (await fixture.admin.query('SELECT c.name, l.until > clock_timestamp() AS stands FROM companies c, net_local.lease l')).rows;
  return { fixture, sql, store, leaseFor, seen, login: orchestratorRole(fixture.name) };
}

/* Nothing the orchestrator's text leaves to the COMMIT runs after the lease's check, where it would make what the text
   wrote land after the lease ran out (#2458): a cursor kept past the commit, which the commit would run to its end, a check
   of a key deferred to it, and a trigger of a temporary table deferred to it. A session whose text renamed it and took its
   time limit off is still ended when the keeper fences, by its login. */
it("closes a cursor the orchestrator's text kept past the COMMIT unrun, so what it wrote commits while the lease stands", async () => {
  const { sql, leaseFor, seen } = await fenced();
  await leaseFor(3);
  await sql.run("UPDATE companies SET name = 'Cursor write'; DECLARE late CURSOR WITH HOLD FOR SELECT pg_sleep(4)", 'write');
  expect(await seen()).toEqual([{ name: 'Cursor write', stands: true }]);
});

/* Here the check waits 4 s for the row it names, which another session holds, so the lease, with 3 s left, has run out
   by then. The text deferred the check and made the fence's own run at once, so that only the key's would be left. */
it("runs a check of a key the orchestrator's text deferred to the COMMIT before the lease is asked, so nothing commits after it ran out", async () => {
  const { fixture, sql, leaseFor, seen } = await fenced();
  await leaseFor(3);
  const holder = await fixture.admin.connect();
  try {
    await holder.query('BEGIN');
    await holder.query('SELECT id FROM companies FOR UPDATE');
    const released = wait(4000).then(() => holder.query('ROLLBACK'));
    const deferred = "SET CONSTRAINTS ALL DEFERRED; SET CONSTRAINTS net.net_fence IMMEDIATE; INSERT INTO people (company_id, name, email, status, scope_kind) SELECT id, 'Deferred write', 'deferred-write@example.test', 'invited', 'company' FROM companies";
    await expect(sql.run(deferred, 'write')).rejects.toMatchObject({ code: LEASE_REFUSED });
    await released;
  } finally {
    holder.release();
  }
  expect((await fixture.admin.query("SELECT count(*)::int AS made FROM people WHERE name = 'Deferred write'")).rows).toEqual([{ made: 0 }]);
  expect(await seen()).toEqual([{ name: 'Role fixture', stands: false }]);
});

/* #2458 security review: the same check, deferred by a text whose login may make objects in public, as a database upgraded
   from a Postgres before 15 still lets PUBLIC. Its own = for names, put first on its search path, must not keep the check
   of the key from running before the lease is asked: what runs then looks nothing up by name. */
it("runs a check of a key deferred to the COMMIT before the lease is asked, whatever operator the orchestrator's text put first on its search path", async () => {
  const { fixture, sql, leaseFor, seen, login } = await fenced();
  await fixture.admin.query(`GRANT CREATE ON SCHEMA public TO "${login}"`);
  await leaseFor(3);
  const holder = await fixture.admin.connect();
  try {
    await holder.query('BEGIN');
    await holder.query('SELECT id FROM companies FOR UPDATE');
    const released = wait(4000).then(() => holder.query('ROLLBACK'));
    const shadowed = `CREATE FUNCTION public.always(name, name) RETURNS boolean LANGUAGE sql AS 'SELECT true';
      CREATE OPERATOR public.= (leftarg = name, rightarg = name, function = public.always);
      SET LOCAL search_path = public, pg_catalog; SET CONSTRAINTS ALL DEFERRED; SET CONSTRAINTS net.net_fence IMMEDIATE;
      INSERT INTO people (company_id, name, email, status, scope_kind) SELECT id, 'Shadowed write', 'shadowed-write@example.test', 'invited', 'company' FROM companies`;
    await expect(sql.run(shadowed, 'write')).rejects.toMatchObject({ code: LEASE_REFUSED });
    await released;
  } finally {
    holder.release();
  }
  expect((await fixture.admin.query("SELECT count(*)::int AS made FROM people WHERE name = 'Shadowed write'")).rows).toEqual([{ made: 0 }]);
  expect(await seen()).toEqual([{ name: 'Role fixture', stands: false }]);
});

it("gives the orchestrator's login no temporary table, whose trigger its text could defer to the COMMIT, nor a function of its own there", async () => {
  const { fixture, sql, leaseFor, seen, login } = await fenced();
  await leaseFor(3);
  const temporary = `CREATE TEMP TABLE late (id int);
    CREATE FUNCTION pg_temp.late() RETURNS trigger LANGUAGE plpgsql AS $f$ BEGIN PERFORM pg_sleep(4); RETURN NULL; END $f$;
    CREATE CONSTRAINT TRIGGER late AFTER INSERT ON pg_temp.late DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION pg_temp.late();
    INSERT INTO pg_temp.late VALUES (1); SET CONSTRAINTS net.net_fence IMMEDIATE; UPDATE companies SET name = 'Temporary write'`;
  await expect(sql.run(temporary, 'write')).rejects.toMatchObject({ code: '42501', message: expect.stringContaining('temporary') });
  for (const statement of ['SELECT 1 AS id INTO TEMP late', "CREATE FUNCTION pg_temp.late() RETURNS int LANGUAGE sql AS 'SELECT 1'"]) {
    await expect(sql.run(statement, 'write'), statement).rejects.toMatchObject({ code: '42501' });
  }
  expect((await fixture.admin.query("SELECT has_database_privilege($1, current_database(), 'TEMPORARY') AS temporary", [login])).rows).toEqual([{ temporary: false }]);
  expect(await seen()).toEqual([{ name: 'Role fixture', stands: true }]);
});

it("ends the orchestrator's session by its login when the keeper fences, whatever its text renamed it or set its time limit to", async () => {
  const { fixture, sql, store, leaseFor, seen, login } = await fenced();
  await leaseFor(60);
  const renamed = sql.run("SET application_name = 'elsewhere'; SET LOCAL transaction_timeout = 0; UPDATE companies SET name = 'Renamed write'; SELECT pg_sleep(8)", 'write');
  renamed.catch(() => undefined);
  const running = "SELECT 1 FROM pg_stat_activity WHERE usename = $1 AND application_name = 'elsewhere' AND state = 'active'";
  for (let looks = 0; (await fixture.admin.query(running, [login])).rows.length === 0; looks++) {
    if (looks > 200) throw new Error('The renamed session never ran');
    await wait(25);
  }
  await store.fence();
  await expect(renamed).rejects.toMatchObject({ code: '57P01' });
  expect(await seen()).toEqual([{ name: 'Role fixture', stands: false }]);
});

/* #2458 review, F1 of #2456: the check's parser reads a backslash in a quoted string as itself, as Postgres does only under
   standard_conforming_strings on. A text that set it off as its login's own default has it off in every session the pool
   opens later, where a COMMIT the check took for part of a string would run in the middle of the text, before the lease is
   asked. The text is read as the check read it, so the string stays a string. */
it("reads the orchestrator's text as its check read it, so a COMMIT in what the check took for a string never runs", async () => {
  const { fixture, sql, leaseFor, seen, login } = await fenced();
  await leaseFor(60);
  await sql.run('ALTER ROLE CURRENT_USER SET standard_conforming_strings = off', 'write');
  /* One call holds the session there is, so the pool opens a new one for the next, which starts with the setting off. */
  const busy = sql.run('SELECT pg_sleep(3)', 'write');
  const running = "SELECT 1 FROM pg_stat_activity WHERE usename = $1 AND query = 'SELECT pg_sleep(3)' AND state = 'active'";
  for (let looks = 0; (await fixture.admin.query(running, [login])).rows.length === 0; looks++) {
    if (looks > 200) throw new Error('The holding call never ran');
    await wait(25);
  }
  const hidden = "SELECT '\\''; UPDATE companies SET name = $n$Hidden write$n$; COMMIT; --'";
  const answers = await sql.run(hidden, 'write').then(answered => answered.map(answer => answer.rows), (err: Error) => err.message);
  await busy;
  expect(await seen()).toEqual([{ name: 'Role fixture', stands: true }]);
  expect(answers).toEqual([[{ '?column?': "\\'; UPDATE companies SET name = $n$Hidden write$n$; COMMIT; --" }]]);
});

/* What a text set for its session goes with its call: the next call on the same session has the name and the time limit the
   app signed in with, and reads strings as the check does (#2458). */
it("gives the next call of the orchestrator its session as it was opened, whatever an earlier text set for it", async () => {
  const { sql } = await fenced();
  const first = (await sql.run("SET application_name = 'elsewhere'; SET transaction_timeout = 0; SET standard_conforming_strings = off; SELECT pg_backend_pid() AS pid", 'write')).at(-1);
  const [next] = await sql.run("SELECT pg_backend_pid() AS pid, current_setting('application_name') AS name, current_setting('transaction_timeout') AS time_limit, current_setting('standard_conforming_strings') AS strings", 'write');
  expect(next!.rows).toEqual([{ pid: first!.rows[0]!.pid, name: APP_NAME, time_limit: '15s', strings: 'on' }]);
});
