import { randomBytes } from 'node:crypto';
import pg from 'pg';
import { APP_NAME, openPool, stripSettings } from './client.js';
import { confirmCommits, keepErrors } from './confirm.js';
import { writeGate } from './gate.js';
import { FENCE_TRIGGER } from './net.js';
import { checkFencedWrite, REFUSED_FUNCTIONS } from './sql-check.js';

export { REFUSED_FUNCTIONS };

/* What one statement gave back: its rows, and how many rows it added, changed or removed. */
export type SqlAnswer = { rows: Record<string, unknown>[]; changed: number };

/* write: the orchestrator's, with Hornhoof's own rights over its own connection. read: the head of Operations', which only reads. */
export type SqlMode = 'write' | 'read';

/* A tool call with an id of its own: the answer the agent will read, made from what the statements answered. */
export type SqlCall = { invocation: string; jobId: string; answer: (results: SqlAnswer[]) => unknown };

/* Agents' own way into the database. Each call is one transaction, the orchestrator's as Hornhoof itself, Operations' under its role. */
export type AgentSql = { run: (text: string, mode: SqlMode, call?: SqlCall) => Promise<SqlAnswer[]>; close: () => Promise<void> };

/* Tables Operations does not read at all. Signing in, joining and installing a node stay out of its reach, and so does
   the public link, whose address goes into machine commands. Plans' sealed sign-ins too: a row put there would reach a
   node as its plan's sign-in. Waits' owners, dates and policies too: a row written by hand could move a promise or quiet
   an alarm, and they name private work. The link's certificate too: it holds the sealed keys, and its mode decides how
   the link runs. And the count of failed sign-ins, as a row taken out of it would give a guesser more tries. The keys of
   git hosts Hornhoof creates repositories with too: a row put there would send a new repository and its key to another
   account. */
export const HIDDEN = ['company_mcp_servers', 'secret_redactions', 'sessions', 'invites', 'node_codes', 'public_links', 'plan_credentials', 'request_internal', 'task_waits', 'wait_policies', 'sign_in_attempts', 'link_tls', 'applied', 'tool_calls', 'authority', 'certificates', 'revoked_certificate_serials', 'peer_secrets', 'machine_tickets', 'machine_online', 'person_keys', 'machine_access', 'computer_runs', 'recovery_keys', 'repo_hosts', 'google_sheets', 'vault_entries', 'vault_log', 'company_phones', 'phone_sessions', 'phone_frames'];
/* Columns that hold a password, a token or a key, or private words: Operations reads none of them. A machine's key goes with
   every join from it, so it is one too. The account a node is signed in to names a person's email. A file's hash names
   its content, so with it a guess at a person's file could be confirmed. */
export const SECRET: Record<string, string[]> = {
  people: ['password_hash'],
  jobs: ['tool_token_hash'],
  subscriptions: ['secret_enc'],
  nodes: ['key_hash', 'account'],
  machines: ['machine_key'],
  departments: ['repo_token_enc', 'repo_token_revision'],
  program_operator_cases: ['capability'],
  attachments: ['bytes', 'sha256'],
  assistants: ['key_hash', 'wake_secret_enc'],
  telegram_bots: ['token_enc'],
  telegram_incoming: ['payload_enc'],
  requests: ['text', 'options', 'explained', 'answer', 'link', 'source_key', 'source_job_id', 'source_sequence', 'triage_agent_id', 'classification'],
  proposals: ['material_snapshot', 'brief', 'items', 'source_key', 'source_job_id', 'source_sequence', 'triage_agent_id', 'classification'],
};
/* Personal assistants' tables, which Operations does not read. */
export const ASSISTANT_TABLES = ['assistants', 'assistant_events', 'assistant_seqs', 'assistant_replies', 'assistant_requests'];
const READER_SECRET = Object.keys(SECRET).filter(table => !ASSISTANT_TABLES.includes(table));
const WRITES = new Set(['INSERT', 'UPDATE', 'DELETE', 'MERGE']);

/* The rights stay the first guard, whatever the check of the text sees: PUBLIC loses EXECUTE on every overload of these, in the
   catalog of this database, so Operations' role cannot call them. Runs at every start, so a new overload is covered too. */
export const REFUSED_NAME_PATTERN = `^(${REFUSED_FUNCTIONS.map(name => name.replace('*', '.*')).join('|')})$`;
export const PUBLIC_REVOKES = `DO $revokes$
DECLARE f regprocedure;
BEGIN
  FOR f IN SELECT p.oid::regprocedure FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
    WHERE n.nspname = 'pg_catalog' AND p.proname ~ '${REFUSED_NAME_PATTERN}' LOOP
    EXECUTE format('REVOKE EXECUTE ON FUNCTION %s FROM PUBLIC', f);
  END LOOP;
END $revokes$`;

/* Every check the text deferred to the COMMIT runs now, but the fence's own. A check of a key may wait as long as another
   session holds the row it names, and a trigger may take its time, so in the COMMIT, after the lease's check, they would make
   what the text wrote land after the lease ran out (#2458). The fence's check stays deferred, so that the COMMIT still asks
   the lease itself, however late it comes. Every name is looked up in pg_catalog, as the text may have set a search path.
   A check of another session's temporary table is not this session's to run, and one in a schema this login may not use
   cannot be named: nothing the text writes can come under it. */
const DEFERRED_CHECKS_NOW = `DO $now$
DECLARE named text;
BEGIN
  SELECT pg_catalog.string_agg(pg_catalog.format('%I.%I', n.nspname, k.conname), ', ') INTO named
    FROM (SELECT DISTINCT c.connamespace, c.conname FROM pg_catalog.pg_constraint c WHERE c.condeferrable) k
    JOIN pg_catalog.pg_namespace n ON n.oid = k.connamespace
    WHERE NOT (n.nspname = 'net' AND k.conname = '${FENCE_TRIGGER}') AND NOT pg_catalog.pg_is_other_temp_schema(n.oid)
      AND pg_catalog.has_schema_privilege(n.oid, 'USAGE');
  IF named IS NOT NULL THEN
    EXECUTE 'SET CONSTRAINTS ' || named || ' IMMEDIATE';
  END IF;
END $now$`;

/* What the orchestrator's call runs right before its COMMIT. Its text may have set any of these for the transaction, and the lease must
   still hold after what the text took: a margin, as the commit itself still takes a moment. Nor may the text leave work to
   the COMMIT, which runs after the lease's check: its deferred checks run first, and its cursors close unrun, as one kept
   past the commit would be run to its end in it. The fence's check is deferred again, as the text may have made it run
   at once, so the rows the call's own record writes are fenced in the COMMIT. */
export const PRE_COMMIT_SETTINGS = `SET LOCAL synchronous_commit = on; SET LOCAL statement_timeout = 0; SET LOCAL client_min_messages = warning; ${DEFERRED_CHECKS_NOW}; CLOSE ALL; SET CONSTRAINTS net.${FENCE_TRIGGER} DEFERRED`;
export const PRE_COMMIT = `${PRE_COMMIT_SETTINGS}; SELECT net.assert_lease('2 s', NULL)`;
/* The same check for a tool call that front gave an id: it also keeps the call's answer and lists the call as applied, in
   the change's own commit. */
export const RECORD_CALL = "SELECT net.assert_lease('2 s', $1, $2, $3::jsonb)";

/* One role per database, so two Hornhoofs on one Postgres do not share it. */
const roleOf = (database: string, suffix: string) => `${database.toLowerCase().replace(/[^a-z0-9_]/g, '_').slice(0, 63 - suffix.length)}${suffix}`;
export const readerRole = (database: string) => roleOf(database, '_reader');
/* The orchestrator's login where the app is fenced. */
export const orchestratorRole = (database: string) => roleOf(database, '_orchestrator');
/* The role builds before 0.32.0 gave the orchestrator, with fewer rights than Hornhoof's own. */
export const formerAgentRole = (database: string) => roleOf(database, '_agent');

/* The orchestrator has every right of Hornhoof itself (Ivan's word of 17 November 2026), so the role it had goes at the
   start, with what it held, its policies, and its guards on agents. */
export const dropFormerRole = (name: string) => `DO $former$
BEGIN
  DROP TRIGGER IF EXISTS "${name}_head_stays" ON agents;
  DROP TRIGGER IF EXISTS "${name}_assistant_kept" ON agents;
  DROP FUNCTION IF EXISTS hornhoof_head_stays();
  DROP FUNCTION IF EXISTS hornhoof_assistant_kept();
  IF EXISTS (SELECT FROM pg_roles WHERE rolname = '${name}') THEN
    DROP OWNED BY "${name}";
    DROP ROLE "${name}";
  END IF;
END $former$`;

const quoted = (names: string[]) => `ARRAY[${names.map(n => `'${n}'`).join(', ')}]::text[]`;
/* A table's columns but some, as SQL that lists them for a column grant. */
const columns = (table: string, but: string[] = []) =>
  `(SELECT string_agg(quote_ident(column_name), ', ') FROM information_schema.columns WHERE table_schema = 'public' AND table_name = '${table}' AND column_name <> ALL (${quoted(but)}))`;
const visible = (table: string) => columns(table, SECRET[table] ?? []);
/* A right to read these tables, column by column, without the secret columns. */
const readVisible = (tables: string[], name: string) =>
  tables.map(table => `  EXECUTE format('GRANT SELECT (%s) ON ${table} TO "${name}"', ${visible(table)});`).join('\n');

/* Makes the role or brings its rights up to date, for tables later updates added too, starting from none. It owns
   nothing, so it cannot change the tables themselves, and as no superuser it reads no server files and runs no programs.
   A call may not sit in an open transaction, and how long it may take is the role's own setting. */
const role = (settings: string[], rights: (name: string) => string) => (name: string) => `DO $grants$
DECLARE t text;
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '${name}') THEN CREATE ROLE "${name}" NOLOGIN; END IF;
${settings.map(setting => `  ALTER ROLE "${name}" ${setting};`).join('\n')}
  ALTER ROLE "${name}" SET idle_in_transaction_session_timeout = '30s';
  REVOKE ALL ON ALL TABLES IN SCHEMA public FROM "${name}";
  REVOKE ALL ON ALL SEQUENCES IN SCHEMA public FROM "${name}";
  GRANT USAGE ON SCHEMA public TO "${name}";
${rights(name)}
END $grants$`;

/* Every table but the hidden ones and those named, one by one. */
const eachTable = (but: string[], grant: string) => `  FOR t IN SELECT tablename FROM pg_tables WHERE schemaname = 'public' AND tablename <> ALL (${quoted([...HIDDEN, ...but])}) LOOP
    EXECUTE format('${grant}', t);
  END LOOP;`;

/* The head of Operations' role reads the rows of every table but the hidden ones, the assistant tables, the assistant
   rows of agents and the secrets, and changes nothing: it has no right to, and each of its transactions is read-only too,
   so a write is told apart from a closed table. It commits nothing, so nothing of the fence is its, and a call may take
   15 seconds. */
export const readerGrantsFor = role(
  ["SET statement_timeout = '15s'"],
  name =>
    `  ALTER ROLE "${name}" SET default_transaction_read_only = on;
${eachTable([...Object.keys(SECRET), ...ASSISTANT_TABLES], `GRANT SELECT ON %I TO "${name}"`)}
${readVisible(READER_SECRET, name)}
  ALTER TABLE agents ENABLE ROW LEVEL SECURITY;
  DROP POLICY IF EXISTS "${name}_agents" ON agents;
  CREATE POLICY "${name}_agents" ON agents FOR SELECT TO "${name}" USING (kind <> 'assistant');`,
);

/* Where the app is fenced, the orchestrator signs in as a plain login of its own: no superuser, a member of no role and the
   owner of nothing. An owner's right, even one inherited from Hornhoof's role, would let its text take a guard or a trigger
   of the fence off, or put a body of its own in a function of the fence, which runs as Hornhoof's role, a superuser. So its
   rights are given to it one by one: it reads every table, its rows in full past any policy, and adds, changes and removes
   the rows of public and net, which the fence holds to the lease; it reads net_local and the migrations; and of the fence's
   functions it calls only the lease's own check, which runs before its commit. It makes, changes, drops and empties
   nothing: an emptied table writes no journal row, and the copies get no change of shape. Nor does it make a temporary
   table, whose trigger it could defer to the COMMIT, or a function of its own in the temporary schema (#2458): that right
   is PUBLIC's in a new database, so PUBLIC loses it in this one, which only Hornhoof's roles sign in to. Hornhoof's own
   keeps it as a superuser, and Operations' makes none, as it only reads. Made again at each start from none, so tables
   later updates added are covered, and nothing an earlier build left it stays: its memberships go, what it owns goes to
   Hornhoof's role, and every right it held. */
export const orchestratorGrantsFor = (name: string) => `DO $grants$
DECLARE
  m record;
  s text;
  f regprocedure;
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '${name}') THEN CREATE ROLE "${name}" NOLOGIN; END IF;
  ALTER ROLE "${name}" NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION BYPASSRLS NOINHERIT;
  ALTER ROLE "${name}" RESET ALL;
  FOR m IN SELECT g.rolname AS granted, b.rolname AS grantor FROM pg_auth_members a
    JOIN pg_roles g ON g.oid = a.roleid JOIN pg_roles b ON b.oid = a.grantor WHERE a.member = '${name}'::regrole LOOP
    EXECUTE format('REVOKE %I FROM %I GRANTED BY %I', m.granted, '${name}', m.grantor);
  END LOOP;
  EXECUTE format('REASSIGN OWNED BY %I TO %I', '${name}', session_user);
  EXECUTE format('DROP OWNED BY %I', '${name}');
  FOR s IN SELECT nspname FROM pg_namespace WHERE nspname IN ('public', 'net', 'net_local', 'drizzle') LOOP
    EXECUTE format('GRANT USAGE ON SCHEMA %I TO %I', s, '${name}');
    IF s IN ('public', 'net') THEN
      EXECUTE format('GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA %I TO %I', s, '${name}');
      EXECUTE format('GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA %I TO %I', s, '${name}');
    ELSE
      EXECUTE format('GRANT SELECT ON ALL TABLES IN SCHEMA %I TO %I', s, '${name}');
    END IF;
  END LOOP;
  FOR f IN SELECT p.oid::regprocedure FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = 'net' AND p.proname = 'assert_lease' LOOP
    EXECUTE format('GRANT EXECUTE ON FUNCTION %s TO %I', f, '${name}');
  END LOOP;
  IF has_database_privilege('public', current_database(), 'TEMPORARY') THEN
    EXECUTE format('REVOKE TEMPORARY ON DATABASE %I FROM PUBLIC', current_database());
  END IF;
END $grants$`;

/* net.assert_lease decides from the rows of net_local alone, so one row of the lease written by hand would take any write
   past the fence. Each table of net_local refuses a change from a session whose own login, session_user, which SET ROLE
   does not move, is neither the table's owner nor a superuser, as the orchestrator's: a second wall behind the rights it
   is given, which write none of net_local. The keeper and the app sign in as Hornhoof itself and write as before, and the
   orchestrator still reads them. Emptying a table fires no trigger of INSERT, UPDATE or DELETE, so it has one of its own.
   The function is made again at each start and given to Hornhoof's role; a trigger is made only where it is not there as
   made, so a start takes no lock on the lease the keeper renews. tgtype 30 is BEFORE, each statement, INSERT, DELETE and UPDATE; 34 is BEFORE, each statement,
   TRUNCATE. */
export const NET_LOCAL_GUARD = `DO $guard$
DECLARE
  t regclass;
  k record;
BEGIN
  IF to_regnamespace('net_local') IS NULL THEN RETURN; END IF;
  CREATE OR REPLACE FUNCTION net_local.owner_writes_only() RETURNS trigger
  LANGUAGE plpgsql SET search_path = pg_catalog, pg_temp AS $fn$
  BEGIN
    IF NOT EXISTS (SELECT FROM pg_catalog.pg_roles r WHERE r.rolname = session_user
        AND (r.rolsuper OR r.oid = (SELECT c.relowner FROM pg_catalog.pg_class c WHERE c.oid = TG_RELID))) THEN
      RAISE EXCEPTION 'Only Hornhoof itself changes %.%, so nothing was changed.', TG_TABLE_SCHEMA, TG_TABLE_NAME USING ERRCODE = '42501';
    END IF;
    RETURN NULL;
  END
  $fn$;
  EXECUTE format('ALTER FUNCTION net_local.owner_writes_only() OWNER TO %I', session_user);
  REVOKE ALL ON FUNCTION net_local.owner_writes_only() FROM PUBLIC;
  FOR t IN SELECT c.oid::regclass FROM pg_class c WHERE c.relnamespace = 'net_local'::regnamespace AND c.relkind IN ('r', 'p') LOOP
    FOR k IN SELECT * FROM (VALUES ('net_local_owner_writes', 30, 'INSERT OR UPDATE OR DELETE'), ('net_local_owner_truncate', 34, 'TRUNCATE')) AS v (name, type, events) LOOP
      IF NOT EXISTS (SELECT FROM pg_trigger g WHERE g.tgrelid = t AND g.tgname = k.name AND g.tgtype = k.type AND g.tgenabled = 'O'
          AND g.tgfoid = 'net_local.owner_writes_only()'::regprocedure AND g.tgqual IS NULL AND g.tgattr::text = '' AND g.tgnargs = 0) THEN
        EXECUTE format('CREATE OR REPLACE TRIGGER %I BEFORE %s ON %s FOR EACH STATEMENT EXECUTE FUNCTION net_local.owner_writes_only()', k.name, k.events, t);
        EXECUTE format('ALTER TABLE %s ENABLE TRIGGER %I', t, k.name);
      END IF;
    END LOOP;
  END LOOP;
END $guard$`;

const answersOf = (result: pg.QueryResult | pg.QueryResult[]): SqlAnswer[] =>
  (Array.isArray(result) ? result : [result]).map(r => ({ rows: r.rows ?? [], changed: WRITES.has(r.command) ? (r.rowCount ?? 0) : 0 }));

/* The text runs between a BEGIN and a COMMIT it did not write. */
export async function inOneTransaction(client: pg.ClientBase, text: string, mode: SqlMode, call?: SqlCall): Promise<SqlAnswer[]> {
  await client.query(mode === 'read' ? 'BEGIN READ ONLY' : 'BEGIN');
  const answers = answersOf((await client.query(text)) as unknown as pg.QueryResult | pg.QueryResult[]);
  if (mode === 'write') await beforeCommit(client, answers, call);
  await client.query('COMMIT');
  return answers;
}

async function beforeCommit(client: pg.ClientBase, answers: SqlAnswer[], call?: SqlCall): Promise<void> {
  if (!call) return void (await client.query(PRE_COMMIT));
  await client.query(PRE_COMMIT_SETTINGS);
  await client.query(RECORD_CALL, [call.invocation, call.jobId, JSON.stringify(call.answer(answers))]);
}

/* The role gets its rights and signs in with a password made fresh at every start and kept only here: the address it signs
   in at. limit: how many sessions it may hold, -1 for no limit. */
async function loginOf(admin: pg.Client, url: string, name: string, grants: string, limit: number): Promise<string> {
  const password = randomBytes(24).toString('hex');
  await admin.query(grants);
  await admin.query(`ALTER ROLE "${name}" WITH LOGIN CONNECTION LIMIT ${limit} PASSWORD '${password}'`);
  const own = new URL(stripSettings(url));
  own.username = name;
  own.password = password;
  return own.toString();
}

/* Operations' role, over its own small pool. */
async function poolOfRole(admin: pg.Client, url: string, name: string, grants: string): Promise<pg.Pool> {
  const pool = new pg.Pool({ connectionString: await loginOf(admin, url, name, grants, 4), max: 2, idleTimeoutMillis: 60_000 });
  pool.on('error', err => console.warn(`Lost an agent's database connection, will open another: ${err.message}`));
  pool.on('connect', client => {
    keepErrors(client);
    confirmCommits(client);
  });
  return pool;
}

/* The orchestrator's text waits at the gate of the app's writes, as the app's own do; Operations' only reads and goes on. */
export const gated = <T>(mode: SqlMode, work: () => Promise<T>): Promise<T> => (mode === 'write' ? writeGate.through(work) : work());

async function runOn(pool: pg.Pool, text: string, mode: SqlMode, call?: SqlCall): Promise<SqlAnswer[]> {
  return gated(mode, () => inOwnTransaction(pool, text, mode, call));
}

/* The database reads the text as its check read it. The parser takes a backslash in a quoted string for itself, as Postgres
   does only under standard_conforming_strings on, and an agent's earlier text could have set it off for its session, or as
   its login's own default for the sessions to come, so that what the check took for a string runs as statements, a COMMIT
   among them (#2458). It is set on for the session before the text, which is read whole before any of it runs. The
   connection goes back to the pool as it was opened: DISCARD ALL drops what a text set for the session, its name and its
   time limit among them, and the settings it signed in with come back. One that cannot be put back is closed. */
const READ_AS_CHECKED = 'SET standard_conforming_strings = on';

async function inOwnTransaction(pool: pg.Pool, text: string, mode: SqlMode, call?: SqlCall): Promise<SqlAnswer[]> {
  const client = await pool.connect();
  try {
    await client.query(READ_AS_CHECKED);
    return await inOneTransaction(client, text, mode, call);
  } catch (err) {
    await client.query('ROLLBACK').catch(() => {});
    throw err;
  } finally {
    client.release(await client.query('DISCARD ALL').then(() => undefined, (err: Error) => err));
  }
}

const orchestratorDropped = (err: Error): void => console.warn(`Lost the orchestrator's database connection, will open another: ${err.message}`);

/* The orchestrator's pool goes as the app's, with its name and settings, so the keeper ends its sessions with the app's when
   the lease goes. Where the app is fenced it signs in as its own login, with no session limit, as Hornhoof's own has none,
   once net_local is guarded from it; a single machine's signs in as Hornhoof itself. */
async function orchestratorPool(admin: pg.Client, url: string, database: string, fenced: boolean): Promise<pg.Pool> {
  if (!fenced) return openPool(url, orchestratorDropped, APP_NAME, { fenced });
  const name = orchestratorRole(database);
  await admin.query(NET_LOCAL_GUARD);
  return openPool(await loginOf(admin, url, name, orchestratorGrantsFor(name), -1), orchestratorDropped, APP_NAME, { fenced });
}

/* pools collects each one as it opens, so that the caller can end them when a later step fails. */
async function openRoles(admin: pg.Client, url: string, fenced: boolean, pools: pg.Pool[]): Promise<AgentSql> {
  await admin.connect();
  await admin.query(PUBLIC_REVOKES);
  const database = (await admin.query<{ db: string }>('SELECT current_database() AS db')).rows[0]!.db;
  await admin.query(dropFormerRole(formerAgentRole(database))).catch(err => console.warn(`The orchestrator's former database role stays: ${(err as Error).message}`));
  const write = await orchestratorPool(admin, url, database, fenced);
  pools.push(write);
  const read = await poolOfRole(admin, url, readerRole(database), readerGrantsFor(readerRole(database)));
  pools.push(read);
  const byMode = { write, read };
  return {
    run: async (text, mode, call) => {
      if (fenced && mode === 'write') await checkFencedWrite(text);
      return runOn(byMode[mode], text, mode, call);
    },
    close: async () => {
      await Promise.all(pools.map(p => p.end()));
    },
  };
}

/* Null, with a warning, when the database does not let Hornhoof make the role of Operations, or where the app is fenced the
   orchestrator's. */
export async function openAgentSql(url: string, fenced = false): Promise<AgentSql | null> {
  const admin = new pg.Client({ connectionString: url });
  keepErrors(admin);
  const pools: pg.Pool[] = [];
  try {
    return await openRoles(admin, url, fenced, pools);
  } catch (err) {
    await Promise.all(pools.map(p => p.end().catch(() => {})));
    console.warn(`Agents get no database access: ${(err as Error).message}`);
    return null;
  } finally {
    await admin.end().catch(() => {});
  }
}
