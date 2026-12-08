import pg from 'pg';
import { orchestratorRole, readerRole, REFUSED_NAME_PATTERN } from '../../db/agent-sql.js';
import { APP_NAME, KEEPER_NAME, stripSettings } from '../../db/client.js';
import { keepErrors } from '../../db/confirm.js';
import { FENCE_TRIGGER, JOURNAL_TRIGGER, type LeaseKind, type LeaseSync, type Term } from '../../db/net.js';
import { LEASE_MS, queryTimeoutMs } from './lease.js';
import type { RenewalAttempt } from './renew-trace.js';

/* A time of its own for one statement: all of it from when the statement is asked, the wait for the one before, the
   connect and the statement itself in it. */
export type Ask = { timeoutMs?: number; renewTrace?: RenewalAttempt };
/* The keeper's own way to the database: plain statements, one after another. */
export type Sql = { query<R = Record<string, unknown>>(text: string, params?: unknown[], ask?: Ask): Promise<{ rows: R[] }> };

/* What a session that sets nothing itself commits under in this database, and where that comes from, as Postgres words
   it: 'configuration file' for a postgresql.conf or postgresql.auto.conf, 'command line', 'database' or 'user'. */
export type CommitSetting = { setting: string; source: string };

/* The lease as the database holds it. The keeper alone writes it: the app and the agents only stand on it, through
   net.assert_lease, and have no right to these tables. */
export type LeaseStore = {
  /* Ends what was held, then a new term above every one this database has seen, in this machine's name. term: the
     term to take, when the keeper was promised one: exactly it, and nothing changes when it is not this machine's or
     not above every term this database has seen. */
  take(kind: LeaseKind, until: Date, sync?: LeaseSync, term?: Term): Promise<Term>;
  /* False when the lease is no longer that term's or has ended. A lease that lapsed is brought back only as one its keeper
     kept past its time, and one that was fenced never, only taken anew.
     timeoutMs: what the renewal may take in all, the sessions it ends included; each statement's own time without it. */
  renew(term: Term, kind: LeaseKind, until: Date, endSessions: boolean, sync?: LeaseSync, timeoutMs?: number, kept?: boolean, trace?: RenewalAttempt): Promise<boolean>;
  fence(): Promise<void>;
  /* How many sessions of the app and the agents it ended. */
  endSessions(): Promise<number>;
  /* What keeps this machine from leading, a line each; none when every fence holds. */
  problems(): Promise<string[]>;
  /* What a session that sets no commit setting of its own gets here. net.assert_lease lets a commit through only under on. */
  commitSetting(): Promise<CommitSetting>;
  /* Puts it right for the sessions there are and the ones to come, as the server's own file: ALTER SYSTEM and a reload. */
  commitOn(): Promise<void>;
  /* How many rows older than a week it removed, of the journal, the sources and the kept answers of tool calls, while this
     machine keeps the data alone and nobody reads them. */
  prune(batch?: number): Promise<number>;
  /* Whether another machine is listed as keeping the company's data. Null: it cannot be told now. */
  othersHoldData(): Promise<boolean | null>;
  close(): Promise<void>;
};

export const PRUNE_BATCH = 2_000;

/* The highest term this database has seen, 0 for one that saw none. */
const SEEN_TERM = `SELECT COALESCE(GREATEST((SELECT max(term_number) FROM net_local.state), (SELECT max(term_number) FROM net_local.lease)), 0)::int AS number`;

/* $5: the term's number when one is given, which is taken only while it is above every term seen; else the next. */
const TAKE = `WITH seen AS (
    SELECT COALESCE(GREATEST((SELECT max(term_number) FROM net_local.state), (SELECT max(term_number) FROM net_local.lease)), 0) AS number
  ), next AS (
    SELECT COALESCE($5::bigint, seen.number + 1) AS number FROM seen WHERE $5::bigint IS NULL OR $5::bigint > seen.number
  ), st AS (
    INSERT INTO net_local.state (term_number, term_machine, term_split, machine, cluster)
    SELECT next.number, $1, false, $1, (SELECT system_identifier::text FROM pg_control_system()) FROM next
    ON CONFLICT (id) DO UPDATE SET term_number = EXCLUDED.term_number, term_machine = EXCLUDED.term_machine, term_split = false, machine = EXCLUDED.machine
    RETURNING term_number
  )
  INSERT INTO net_local.lease (term_number, term_machine, term_split, kind, until, sync)
  SELECT st.term_number, $1, false, $2, $3, $4 FROM st
  ON CONFLICT (id) DO UPDATE SET term_number = EXCLUDED.term_number, term_machine = EXCLUDED.term_machine, term_split = false, kind = EXCLUDED.kind, until = EXCLUDED.until, sync = EXCLUDED.sync
  RETURNING term_number::int AS number`;

/* The flag in the same statement as the new end, so no lease ever stands longer under a flag that holds no more. A
   renewal that names no flag keeps the one the lease has. */
const RENEW_SET = `UPDATE net_local.lease SET kind = $4, until = $5, sync = COALESCE($6, sync)
  WHERE (term_number, term_machine, term_split) = ($1, $2, $3) AND until >`;
const RENEW = `${RENEW_SET} clock_timestamp() RETURNING 1`;
/* For a lease its keeper kept past its time: the same term goes on, lapsed or not, unless it was fenced. Its new end is
   a lease after its proof, so even one that lands late gives no more than a renewal in time would have. */
const RENEW_KEPT = `${RENEW_SET} '-infinity' RETURNING 1`;
const renewalSql = (kept: boolean | undefined): string => (kept ? RENEW_KEPT : RENEW);

const FENCE = `UPDATE net_local.lease SET until = '-infinity'`;

/* The app's sessions by their name, and the agents' by their login: a text of theirs may rename its session, but not
   change who signed in (#2458). */
const END_SESSIONS = `SELECT count(*) FILTER (WHERE pg_terminate_backend(pid))::int AS ended FROM pg_stat_activity
  WHERE datname = current_database() AND pid <> pg_backend_pid() AND (application_name = $1 OR usename = ANY($2::text[]))`;

/* One statement, so that all three go or none: journal rows, the steps of sources, and the kept answers of tool calls whose
   job no longer runs, each older than a week and a batch at most. Only while this machine's lease stands under a flag,
   and no merge waits to be applied or checked, as a merge reads the journal from where the two sides parted. Where
   other machines keep copies, only what every copy that follows already holds: a copy knows by the leader's pulse how
   far it reaches, and whatever is newer than the oldest of those stays for it. A copy still being made, one that
   stopped, and one whose slot is lost make themselves again from what the leader holds then, and hold nothing back. A
   prune that took a journal row says how far back the journal now goes, and lets go of what merges noted of rows older
   than that. */
const HELD = `EXISTS (SELECT FROM net_local.lease WHERE sync IS NOT NULL AND until > clock_timestamp()) AND NOT EXISTS (SELECT FROM net.merges WHERE status IN ('pending', 'applied'))`;
const WEEK_OLD = `at < now() - interval '7 days'`;
const COPIES_HOLD = `at < COALESCE((
    SELECT min(m.copy_at) FROM public.machines m
    WHERE m.role = 'data' AND m.revoked_at IS NULL AND m.network_id IS DISTINCT FROM $2 AND m.copy_state = 'ready' AND m.copy_at IS NOT NULL
      AND NOT EXISTS (SELECT FROM pg_replication_slots slot WHERE slot.slot_name = m.copy_name AND slot.wal_status = 'lost')
  ), 'infinity')`;
/* old: the rows of a table that may go; c.old for a table that goes by another name in its statement. */
const pruneWith = (copies: boolean): string => {
  const old = (prefix = ''): string => `${prefix}${WEEK_OLD}${copies ? ` AND ${prefix}${COPIES_HOLD}` : ''}`;
  return `WITH journal_gone AS (
    DELETE FROM net.journal WHERE id IN (SELECT id FROM net.journal WHERE ${old()} ORDER BY at LIMIT $1) AND ${HELD} RETURNING 1
  ), sources_gone AS (
    DELETE FROM public.applied WHERE source IN (SELECT source FROM public.applied WHERE ${old()} ORDER BY at LIMIT $1) AND ${HELD} RETURNING 1
  ), calls_gone AS (
    DELETE FROM public.tool_calls WHERE id IN (
      SELECT c.id FROM public.tool_calls c JOIN public.jobs j ON j.id = c.job_id WHERE ${old('c.')} AND j.status <> 'running' ORDER BY c.at LIMIT $1
    ) AND ${HELD} RETURNING 1
  ), horizon AS (
    INSERT INTO net.horizon (below) SELECT now() - interval '7 days' WHERE EXISTS (SELECT FROM journal_gone)
    ON CONFLICT (id) DO UPDATE SET below = EXCLUDED.below RETURNING below
  ), noted_gone AS (
    DELETE FROM net.merge_consumed WHERE ${WEEK_OLD} AND EXISTS (SELECT FROM horizon) RETURNING 1
  ) SELECT ((SELECT count(*) FROM journal_gone) + (SELECT count(*) FROM sources_gone) + (SELECT count(*) FROM calls_gone))::int AS pruned, $2::text IS NOT NULL AS named`;
};
/* The keeper of a new build runs a while on the schema of the build before, which knows no copies: it prunes as one
   machine does until the app has migrated. */
const HAS_COPIES = `SELECT EXISTS (SELECT 1 FROM pg_attribute WHERE attrelid = to_regclass('public.machines') AND attname = 'copy_at' AND NOT attisdropped) AS there`;
/* The keeper of a new build runs a while on the schema of the build before, which has no record of merges: it prunes
   nothing until the app has migrated. */
const HAS_MERGES = `SELECT to_regclass('net.merges') IS NOT NULL AND to_regclass('net.horizon') IS NOT NULL AND to_regclass('net.merge_consumed') IS NOT NULL AS there`;

/* The keeper of a new build runs a while on the schema of the build before, which has no roles yet: it asks first. */
const HAS_ROLES = `SELECT EXISTS (SELECT 1 FROM pg_attribute WHERE attrelid = to_regclass('public.machines') AND attname = 'role' AND NOT attisdropped) AS there`;
const OTHER_DATA = `SELECT EXISTS (SELECT FROM public.machines WHERE role = 'data' AND revoked_at IS NULL AND network_id IS DISTINCT FROM $1) AS there`;

/* Any right on a table at all. */
const CHANGE_RIGHTS = ['INSERT', 'UPDATE', 'DELETE', 'TRUNCATE', 'REFERENCES', 'TRIGGER'].join(', ');
const TABLE_RIGHTS = `SELECT, ${CHANGE_RIGHTS}`;
/* The tables of public that say where a change came from: an agent that could write them could make a retry run twice. */
const SOURCE_TABLES = ['applied', 'tool_calls'];

/* Every fence, in the order a person would mend them. A trigger counts only as Hornhoof leaves it: enabled the ordinary
   way, and the fence deferred to the commit. $2 holds both agents' roles, $4 Operations' and $5 the orchestrator's login,
   which reads net_local and writes net and the source tables by right: it is held to changing none of net_local, and to
   making no temporary table, whose trigger it could defer to the COMMIT (#2458). */
const PROBLEMS = `SELECT line FROM (
    SELECT 1 AS at, format('public.%s has no journal trigger', p.name) AS line FROM net.public_tables() p
      WHERE NOT EXISTS (SELECT FROM pg_trigger t WHERE t.tgrelid = p.tbl AND t.tgname = '${JOURNAL_TRIGGER}' AND t.tgenabled = 'O')
    UNION ALL
    SELECT 2, format('net.%s has no fence trigger', c.relname) FROM pg_class c
      WHERE c.relnamespace = 'net'::regnamespace AND c.relkind = 'r'
        AND NOT EXISTS (SELECT FROM pg_trigger t WHERE t.tgrelid = c.oid AND t.tgname = '${FENCE_TRIGGER}' AND t.tgenabled = 'O' AND t.tgdeferrable AND t.tginitdeferred)
    UNION ALL
    SELECT 3, format('PUBLIC may still run %s', p.oid::regprocedure) FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
      WHERE ((n.nspname = 'pg_catalog' AND p.proname ~ $1) OR n.nspname = 'net') AND has_function_privilege('public', p.oid, 'EXECUTE')
    UNION ALL
    SELECT 4, format('%s is a superuser', r.rolname) FROM pg_roles r WHERE r.rolname = ANY($2::text[]) AND r.rolsuper
    UNION ALL
    SELECT 5, format('%s may signal other sessions', r.rolname) FROM pg_roles r
      WHERE r.rolname = ANY($2::text[]) AND pg_has_role(r.oid, 'pg_signal_backend', 'MEMBER')
    UNION ALL
    SELECT 6, format('%s may reach %s.%s', r.rolname, n.nspname, c.relname) FROM pg_roles r, pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
      WHERE r.rolname = $4 AND c.relkind = 'r'
        AND (n.nspname IN ('net', 'net_local') OR (n.nspname = 'public' AND c.relname = ANY($3::text[])))
        AND has_table_privilege(r.oid, c.oid, '${TABLE_RIGHTS}')
    UNION ALL
    SELECT 7, format('%s may change %s.%s', r.rolname, n.nspname, c.relname) FROM pg_roles r, pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
      WHERE r.rolname = $5 AND c.relkind = 'r' AND n.nspname = 'net_local'
        AND has_table_privilege(r.oid, c.oid, '${CHANGE_RIGHTS}')
    UNION ALL
    SELECT 8, format('%s may make temporary tables', r.rolname) FROM pg_roles r
      WHERE r.rolname = $5 AND has_database_privilege(r.oid, current_database(), 'TEMPORARY')
    UNION ALL
    SELECT 9, format('%s may run %s', r.rolname, p.oid::regprocedure) FROM pg_roles r, pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
      WHERE r.rolname = ANY($2::text[]) AND n.nspname = 'net' AND p.proname <> 'assert_lease' AND has_function_privilege(r.oid, p.oid, 'EXECUTE')
    UNION ALL
    SELECT 10, format('max_prepared_transactions is %s, not 0', current_setting('max_prepared_transactions'))
      WHERE current_setting('max_prepared_transactions') <> '0'
  ) found ORDER BY at, line`;

/* PUBLIC's right to make temporary tables, which every new database gives it, and the orchestrator's login with it. The
   app's grants take it each time it opens the agents' tool, but a machine whose open failed, or that holds a copy made
   anew, would read for good: the fence that does not hold keeps it from leading, and only entering lead opens the tool
   again. So the keeper takes it itself before it looks, as Hornhoof's own role, and the look finds it only where that
   could not be done, as on a database that refuses a change (#2458). */
const NO_PUBLIC_TEMP = `DO $temp$
BEGIN
  IF pg_catalog.has_database_privilege('public', pg_catalog.current_database(), 'TEMPORARY') THEN
    EXECUTE pg_catalog.format('REVOKE TEMPORARY ON DATABASE %I FROM PUBLIC', pg_catalog.current_database());
  END IF;
END $temp$`;

const COMMIT_SETTING = `SELECT setting, source FROM pg_settings WHERE name = 'synchronous_commit'`;

type ClosableSql = Sql & { close?(): Promise<void> };

type AgentRoles = { reader: string; orchestrator: string };

/* The agents' roles are named after the database, which does not change under a connection: Operations', and the
   orchestrator's own login where the app is fenced. */
function roleLookup(): (on: Sql) => Promise<AgentRoles> {
  let cached: AgentRoles | null = null;
  return async (on: Sql): Promise<AgentRoles> => {
    if (cached) return cached;
    const { rows } = await on.query<{ name: string }>('SELECT current_database() AS name');
    cached = { reader: readerRole(rows[0]!.name), orchestrator: orchestratorRole(rows[0]!.name) };
    return cached;
  };
}

const bothRoles = (roles: AgentRoles): string[] => [roles.reader, roles.orchestrator];

async function takeLease(sql: Sql, machineId: string, fence: () => Promise<void>, kind: LeaseKind, until: Date, sync: LeaseSync, term?: Term): Promise<Term> {
  if (term) {
    /* Looked at before anything ends, so a term that cannot be taken leaves the lease as it stands. */
    const seen = (await sql.query<{ number: number }>(SEEN_TERM)).rows[0]!.number;
    if (term.machine !== machineId || term.split || term.number <= seen) throw new Error(`the term ${term.number} of ${term.machine} cannot be taken here: this database stands under term ${seen}`);
  }
  await fence();
  const { rows } = await sql.query<{ number: number }>(TAKE, [machineId, kind, until, sync, term?.number ?? null]);
  if (!rows[0]) throw new Error(`the term ${String(term?.number)} is not above every term this database has seen`);
  return { number: rows[0].number, machine: machineId, split: false };
}

async function pruneJournal(bg: Sql, machineId: string, batch: number): Promise<number> {
  if (!(await bg.query<{ there: boolean }>(HAS_MERGES)).rows[0]!.there) return 0;
  const copies = (await bg.query<{ there: boolean }>(HAS_COPIES)).rows[0]!.there;
  return (await bg.query<{ pruned: number }>(pruneWith(copies), [batch, machineId])).rows[0]!.pruned;
}

/* The lease says this machine keeps the data alone. With another data machine listed that would be untrue, and the
   two could both lead: this machine then holds no such lease. */
async function checkOthersHoldData(bg: Sql, machineId: string): Promise<boolean | null> {
  try {
    if (!(await bg.query<{ there: boolean }>(HAS_ROLES)).rows[0]!.there) return false;
    return (await bg.query<{ there: boolean }>(OTHER_DATA, [machineId])).rows[0]!.there;
  } catch {
    return null;
  }
}

async function closeSessions(sql: ClosableSql, bg: ClosableSql, plain?: ClosableSql): Promise<void> {
  try {
    await sql.close?.();
  } finally {
    try {
      if (bg !== sql) await bg.close?.();
    } finally {
      await plain?.close?.();
    }
  }
}

/* A timeout that follows the disk can grow while a session stands, and such a session renews the lease, whose renewal is
   waited for as long as the lease stands: the session's own limit is a whole lease, so the server cancels nothing the
   keeper still waits for. */
const serverStatementTimeoutMs = (given: number | (() => number), currentMs: number): number =>
  Math.max(1, Math.ceil(typeof given === 'function' ? Math.max(currentMs, LEASE_MS) : currentMs));

type EndSessions = (by: number | null) => Promise<number>;

async function renewLease(
  sql: Sql, endSessions: EndSessions, term: Term, kind: LeaseKind, until: Date, ending: boolean,
  sync?: LeaseSync, timeoutMs?: number, kept?: boolean, trace?: RenewalAttempt,
): Promise<boolean> {
  const by = deadline({ timeoutMs });
  const ask = askUntil(by);
  const { rows } = await sql.query(renewalSql(kept), [term.number, term.machine, term.split, kind, until, sync ?? null], trace ? { ...ask, renewTrace: trace } : ask);
  if (rows.length === 0) return false;
  if (ending) {
    trace?.endingSessions();
    await endSessions(by);
  }
  return true;
}

/* plain: a session that sets nothing, for what a session gets of the database; without one the keeper's own session says,
   which holds a commit setting of its own. It is closed after each look, since a session keeps the settings it opened with.
   backgroundSql: a second session of the keeper for the checks and the pruning, so that they never hold up the renewal of
   the lease on the first. */
export function leaseStore(sql: ClosableSql, opts: { machineId: string; backgroundSql?: ClosableSql; plain?: ClosableSql }): LeaseStore {
  const bg = opts.backgroundSql ?? sql;
  const agentRoles = roleLookup();
  /* by: when the caller's time is up; what is left of it is read once the roles are known. */
  const endSessions: EndSessions = async by => {
    const roles = await agentRoles(sql);
    return (await sql.query<{ ended: number }>(END_SESSIONS, [APP_NAME, bothRoles(roles)], askUntil(by))).rows[0]!.ended;
  };
  const fence = async (): Promise<void> => {
    await sql.query(FENCE);
    await endSessions(null);
  };
  return {
    take: (kind, until, sync = 'alone', term) => takeLease(sql, opts.machineId, fence, kind, until, sync, term),
    renew: (...args) => renewLease(sql, endSessions, ...args),
    fence,
    endSessions: () => endSessions(null),
    problems: async () => {
      const roles = await agentRoles(bg);
      await bg.query(NO_PUBLIC_TEMP).catch(() => undefined);
      return (await bg.query<{ line: string }>(PROBLEMS, [REFUSED_NAME_PATTERN, bothRoles(roles), SOURCE_TABLES, roles.reader, roles.orchestrator])).rows.map(row => row.line);
    },
    async commitSetting() {
      try {
        return (await (opts.plain ?? sql).query<CommitSetting>(COMMIT_SETTING)).rows[0]!;
      } finally {
        await opts.plain?.close?.();
      }
    },
    async commitOn() {
      await sql.query(`ALTER SYSTEM SET synchronous_commit = 'on'`);
      await sql.query('SELECT pg_reload_conf()');
    },
    prune: (batch = PRUNE_BATCH) => pruneJournal(bg, opts.machineId, batch),
    othersHoldData: () => checkOthersHoldData(bg, opts.machineId),
    close: () => closeSessions(sql, bg, opts.plain),
  };
}

type KeeperConnection = {
  timeoutMs: () => number;
  connected: (connectMs: number, trace?: RenewalAttempt) => Promise<pg.Client>;
  drop: () => void;
};

/* by: when the query's own time is up, by the monotonic clock; null for the timeout as given, at each connect and each
   query. Never 0, which pg reads as no limit at all. */
async function runKeeperStatement<R>(
  connection: KeeperConnection, text: string, params: unknown[] | undefined, by: number | null, trace?: RenewalAttempt,
): Promise<{ rows: R[] }> {
  const left = (): number => msLeft(by, connection.timeoutMs);
  refuseWhenUp(by);
  try {
    const client = await connection.connected(left(), trace);
    const statement: pg.QueryConfig & { query_timeout: number } = { text, values: params, query_timeout: left() };
    const answer = trace
      ? trace.dispatch(() => client.query(statement), (client as pg.Client & { processID?: number }).processID, statement.query_timeout)
      : client.query(statement);
    const { rows } = await answer;
    trace?.acknowledged(rows.length);
    return { rows: rows as R[] };
  } catch (err) {
    trace?.driverFailed(err);
    connection.drop();
    throw err;
  }
}

/* One connection at a time under the keeper's name, with no statement timeout of the database's own: each connect and each
   query has timeoutMs, and one that fails or runs out drops its connection without waiting for it to end, so the next
   query opens a new one. A timeout given as a function is read at each connect and each query, so it can follow what
   the disk measures. A commit counts here once this machine wrote it (synchronous_commit local): the lease is a fact
   of this machine alone. Its Postgres session also carries statement_timeout, so a timed-out statement is cancelled on
   the server instead of lingering after the drop. Queries run one after another, each waiting for the one before to
   settle. A query asked with a time of its own gets no more than that in all: it is refused once the time is up, even
   while it still waits for the one before, and the connect it needs and the statement share what is left of it, and
   it is not sent at all when nothing is left by its turn. plain: a session with no setting of its own, as any session
   left to the database's would be. */
export function keeperSql(url: string, opts: { timeoutMs?: number | (() => number); plain?: boolean } = {}): Sql & { close(): Promise<void> } {
  const given = opts.timeoutMs ?? 2000;
  const timeoutMs = (): number => (typeof given === 'function' ? given() : given);
  let client: pg.Client | null = null;
  let last: Promise<unknown> = Promise.resolve();
  const drop = (): void => {
    const gone = client;
    client = null;
    void gone?.end().catch(() => {});
  };
  /* connectMs: what the connect may take; the session's own limit goes by the timeout as given, whatever the query left. */
  const connected = async (connectMs: number, trace?: RenewalAttempt): Promise<pg.Client> => {
    if (client) return client;
    trace?.connecting();
    const next = new pg.Client({
      connectionString: stripSettings(url),
      application_name: KEEPER_NAME,
      ...(opts.plain ? {} : { options: `-c synchronous_commit=local -c statement_timeout=${serverStatementTimeoutMs(given, timeoutMs())}` }),
      connectionTimeoutMillis: connectMs,
    });
    keepErrors(next);
    next.on('error', () => { if (client === next) client = null; });
    await next.connect();
    client = next;
    return next;
  };
  const connection = { timeoutMs, connected, drop };
  return {
    query<R = Record<string, unknown>>(text: string, params?: unknown[], ask?: Ask): Promise<{ rows: R[] }> {
      const by = deadline(ask);
      const answer = last.then(() => runKeeperStatement<R>(connection, text, params, by, ask?.renewTrace));
      last = answer.catch(() => {});
      return inTime(answer, by);
    },
    async close() {
      await last;
      drop();
    },
  };
}

export class KeeperQueryDeadline extends Error {}

const outOfTime = (): Error => new KeeperQueryDeadline('Query read timeout: the time this statement was given ran out');

/* When the time asked from now is up, by the monotonic clock; null when no time was given. */
const deadline = (ask: Ask | undefined): number | null => (ask?.timeoutMs === undefined ? null : performance.now() + ask.timeoutMs);
/* What is left until by, as a statement's own time; none when no time was given. */
const askUntil = (by: number | null): Ask | undefined => (by === null ? undefined : { timeoutMs: by - performance.now() });
/* What is left until by, never 0, which pg reads as no limit at all; the timeout as given when there is no by. */
const msLeft = (by: number | null, given: () => number): number => (by === null ? given() : Math.max(1, Math.ceil(by - performance.now())));
/* A statement whose time is already up by its turn is not sent at all. */
const refuseWhenUp = (by: number | null): void => {
  if (by !== null && performance.now() >= by) throw outOfTime();
};

/* The answer, or a refusal once by passes: a query still waiting for the one before it is never waited for past its
   time. One that runs then ends by its own timeouts and drops its connection. Without a by, the answer as it comes. */
function inTime<T>(answer: Promise<T>, by: number | null): Promise<T> {
  if (by === null) return answer;
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(outOfTime()), Math.max(0, by - performance.now()));
    answer.then(
      value => {
        clearTimeout(timer);
        resolve(value);
      },
      (err: unknown) => {
        clearTimeout(timer);
        reject(err instanceof Error ? err : new Error(String(err)));
      },
    );
  });
}

/* The keeper's sessions for the lease and its checks: each statement may take what the disk's fsync p99, as the lease
   measures it, gives it. */
export function leaseSql(url: string, fsyncP99: () => number | null): Sql & { close(): Promise<void> } {
  return keeperSql(url, { timeoutMs: () => queryTimeoutMs(fsyncP99()) });
}

/* The name a lease is held under on a machine that was given no id. */
export const UNNAMED_MACHINE = 'unnamed';

/* The lease is held in this machine's database, so without one there is none to hold. A machine without an id, as a
   company started from the compose file by hand is, still leads: under a name of its own, alone, and in no network.
   Lease writes and background maintenance use separate connections, so slow catalog checks or pruning cannot starve
   ten-second lease renewals. */
export function leaseOfMachine(
  config: { databaseUrl?: string | null; machineId: string | null },
  log: (line: string) => void,
  open: (url: string) => Sql & { close?(): Promise<void> } = keeperSql,
  plain: (url: string) => Sql & { close?(): Promise<void> } = url => keeperSql(url, { plain: true, timeoutMs: 5000 }),
): LeaseStore | null {
  if (!config.databaseUrl) {
    log('The keeper takes no lease: DATABASE_URL is not set.');
    return null;
  }
  if (!config.machineId) log('HORNHOOF_MACHINE_ID is not set, so this machine leads under a name of its own and joins no network. Run the install command to give it one.');
  return leaseStore(open(config.databaseUrl), { machineId: config.machineId ?? UNNAMED_MACHINE, backgroundSql: open(config.databaseUrl), plain: plain(config.databaseUrl) });
}
