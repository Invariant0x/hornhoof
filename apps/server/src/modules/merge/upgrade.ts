import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { sql } from 'drizzle-orm';
import { readMigrationFiles } from 'drizzle-orm/migrator';
import { drizzle } from 'drizzle-orm/node-postgres';
import pg from 'pg';
import type { Ctx } from '../../app.js';
import type { Config } from '../../config.js';
import { applyMissingMigrations, MIGRATE_NAME, migrateDb, MIGRATIONS, openPool, type Db } from '../../db/client.js';
import { keepErrors } from '../../db/confirm.js';
import { REPORT_FRESH_MS } from '../copies/qualify.js';
import { MERGE_COPY_NAME } from '../keeper/copy.js';
import { findThisMachine } from '../network/store.js';
import { MergeRefused } from './apply.js';
import { DIFFERENT, factsOf, sameShape, type Query } from './facts.js';
import { queryOf, quote } from './leader.js';
import { ownSource, sourceUrl, type MergeSource } from './source.js';

/* The old database a machine kept can be of an older version of Hornhoof than this server's, as one that led before the
   company moved back to a machine that was updated since. It is merged from a working copy of this server's own: a
   database made empty, brought through the migrations that one ran, filled with its rows, and then brought to this
   server's schema by the migrations it lacked, as an update of its machine would do. The machine's database is only
   read. */
export type Workbench = {
  build(folder: string): Promise<void>;
  /* The work writes the rows on one connection on which no trigger and no foreign key acts. */
  load(work: (query: Query) => Promise<unknown>): Promise<void>;
  update(): Promise<void>;
  read(label: string): Promise<MergeSource>;
  drop(): Promise<void>;
};
/* sweep: drops what an app that stopped in the middle of a merge left. */
export type Workbenches = { make(merge: string): Promise<Workbench>; sweep(): Promise<void> };

const GIB = 2 ** 30;
/* Left free beside the working copy and what its migrations write. */
const SPARE_BYTES = 5 * GIB;
const NOT_KNOWN = 'No working copy of that database is made yet: how much disk space is free on this server is not known.';
const gib = (bytes: number): string => (bytes / GIB).toFixed(1);
const tooSmall = (need: number, free: number): string => `No working copy of that database is made: it needs ${gib(need)} GB of disk free on this server, which has ${gib(free)} GB.`;

/* The migrations that database ran, when those are some of this server's and not all of them, and its shape is not
   this server's; else null, as no working copy is wanted or would help. */
async function ranThere(q: Query, src: Query): Promise<Set<number> | null> {
  if (sameShape(await factsOf(q), await factsOf(src)) === null) return null;
  const [table] = await src<{ there: boolean }>(`SELECT to_regclass('drizzle.__drizzle_migrations') IS NOT NULL AS there`);
  if (!table?.there) return null;
  const ran = new Set((await src<{ at: string }>('SELECT created_at::text AS at FROM drizzle.__drizzle_migrations')).map(row => Number(row.at)));
  const ours = new Set(readMigrationFiles({ migrationsFolder: MIGRATIONS }).map(migration => migration.folderMillis));
  const older = ran.size < ours.size && [...ran].every(at => ours.has(at));
  return older ? ran : null;
}

/* The disk space this server's machine said is free, when it said so lately. */
async function freeHere(ctx: Pick<Ctx, 'db' | 'config' | 'clock'>): Promise<number | null> {
  const mine = await findThisMachine(ctx.db, ctx.config);
  if (!mine) return null;
  const [row] = await queryOf(ctx.db)<{ free: number | null; at: Date | string | null }>('SELECT disk_free::float8 AS free, report_at AS at FROM public.machines WHERE id = $1::uuid', [mine.id]);
  if (!row?.at || ctx.clock() - new Date(row.at).getTime() > REPORT_FRESH_MS) return null;
  return row.free;
}

/* A working copy takes about what that database does, and its migrations may write as much again. None is started
   that this server's disk may not hold. */
async function roomFor(ctx: Pick<Ctx, 'db' | 'config' | 'clock'>, src: Query): Promise<void> {
  const free = await freeHere(ctx);
  if (free === null) throw new MergeRefused(NOT_KNOWN);
  const [sized] = await src<{ bytes: number }>('SELECT pg_database_size(current_database())::float8 AS bytes');
  const need = 2 * Number(sized!.bytes) + SPARE_BYTES;
  if (free < need) throw new MergeRefused(tooSmall(need, free));
}

/* A copy of the migrations folder that names only those given, for as long as it is used. */
async function folderOf(ran: Set<number>, use: (folder: string) => Promise<void>): Promise<void> {
  const folder = await mkdtemp(join(tmpdir(), 'hornhoof-merge-migrations-'));
  try {
    const journal = JSON.parse(await readFile(join(MIGRATIONS, 'meta/_journal.json'), 'utf8')) as { entries: { tag: string; when: number }[] };
    const entries = journal.entries.filter(entry => ran.has(entry.when));
    await mkdir(join(folder, 'meta'));
    await Promise.all(entries.map(({ tag }) => copyFile(join(MIGRATIONS, `${tag}.sql`), join(folder, `${tag}.sql`))));
    await writeFile(join(folder, 'meta/_journal.json'), JSON.stringify({ ...journal, entries }));
    await use(folder);
  } finally {
    await rm(folder, { recursive: true, force: true });
  }
}

/* Every column of the company's two schemas. */
const COLUMNS = `SELECT n.nspname AS schema, c.relname AS "table", a.attname AS name, format_type(a.atttypid, a.atttypmod) AS type, a.attgenerated <> '' AS generated
  FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace JOIN pg_catalog.pg_attribute a ON a.attrelid = c.oid
  WHERE n.nspname IN ('public', 'net') AND c.relkind = 'r' AND a.attnum > 0 AND NOT a.attisdropped
  ORDER BY n.nspname, c.relname, a.attnum`;
const SEQUENCES = `SELECT format('%I.%I', schemaname, sequencename) AS name, last_value::text AS at
  FROM pg_catalog.pg_sequences WHERE schemaname IN ('public', 'net') AND last_value IS NOT NULL`;

type Column = { schema: string; table: string; name: string; type: string; generated: boolean };

/* The bytes an older Hornhoof kept in the rows of attachments: the migration that moved files into the store dropped
   the column only where it held none, so a database made empty lacks it. */
const isBytes = (column: Column): boolean => column.schema === 'public' && column.table === 'attachments' && column.name === 'bytes';
const placeOf = (column: Column): string => JSON.stringify([column.schema, column.table, column.name]);
const shapeOf = (columns: Column[]): string => columns.filter(column => !isBytes(column)).map(column => `${placeOf(column)} ${column.type}`).sort().join('\n');

/* The columns of each table, by the table's quoted name. */
function tablesOf(columns: Column[]): Map<string, Column[]> {
  const tables = new Map<string, Column[]>();
  for (const column of columns) {
    const table = `${quote(column.schema)}.${quote(column.table)}`;
    tables.set(table, [...(tables.get(table) ?? []), column]);
  }
  return tables;
}

/* Rows are read a page at a time through a cursor in the source's own snapshot; of a table that holds bytes, a few. */
const PAGE = 500;
const BYTES_PAGE = 5;

/* One table's rows, each value as the text its type writes and reads back, so nothing is lost on the way. */
async function copyTable(src: Query, dst: Query, table: string, columns: Column[]): Promise<void> {
  const written = columns.filter(column => !column.generated);
  const names = written.map(column => quote(column.name));
  const insert = `INSERT INTO ${table} (${names.join(', ')}) OVERRIDING SYSTEM VALUE
    SELECT ${written.map((column, at) => `(r ->> ${at})::${column.type}`).join(', ')} FROM jsonb_array_elements($1::jsonb) r`;
  const page = written.some(column => column.type === 'bytea') ? BYTES_PAGE : PAGE;
  await src(`DECLARE hornhoof_rows NO SCROLL CURSOR FOR SELECT to_jsonb(ARRAY[${names.map(name => `t.${name}::text`).join(', ')}])::text AS row FROM ${table} t`);
  for (;;) {
    const rows = await src<{ row: string }>(`FETCH FORWARD ${page} FROM hornhoof_rows`);
    if (rows.length === 0) break;
    await dst(insert, [`[${rows.map(found => found.row).join(',')}]`]);
  }
  await src('CLOSE hornhoof_rows');
}

/* The columns of the working copy, with the column of old file bytes added when the source holds one. */
async function columnsFor(dst: Query, theirs: Column[]): Promise<Column[]> {
  const made = await dst<Column>(COLUMNS);
  if (!theirs.some(isBytes) || made.some(isBytes)) return made;
  await dst('ALTER TABLE public.attachments ADD COLUMN bytes bytea');
  return dst<Column>(COLUMNS);
}

/* The rows of that database in place of whatever its migrations wrote into the empty one, and each sequence where it
   stood there. A database whose tables are not what its own migrations make is not brought at all. Every name and type
   that goes into a statement is the working copy's own, once both sides hold the same ones. */
async function bring(src: Query, dst: Query): Promise<void> {
  const theirs = await src<Column>(COLUMNS);
  const ours = await columnsFor(dst, theirs);
  if (shapeOf(theirs) !== shapeOf(ours)) throw new MergeRefused(DIFFERENT);
  const held = new Set(theirs.map(placeOf));
  const tables = tablesOf(ours.filter(column => held.has(placeOf(column))));
  for (const table of tables.keys()) await dst(`DELETE FROM ${table}`);
  for (const [table, columns] of tables) await copyTable(src, dst, table, columns);
  for (const row of await src<{ name: string; at: string }>(SEQUENCES)) await dst('SELECT setval(to_regclass($1::text), $2::bigint)', [row.name, row.at]);
}

const discard = (bench: Workbench): Promise<void> => bench.drop().catch(() => undefined);

/* A working copy of the source, at this server's version, which goes once it is closed. One that cannot be dropped
   then is swept before a later merge. */
async function workingCopy(ctx: Pick<Ctx, 'db' | 'config' | 'clock'>, merge: string, source: MergeSource, ran: Set<number>, benches: Workbenches): Promise<MergeSource> {
  await roomFor(ctx, source.query);
  const bench = await benches.make(merge);
  try {
    await folderOf(ran, folder => bench.build(folder));
    await bench.load(query => bring(source.query, query));
    await bench.update();
    const read = await bench.read(source.label);
    return { label: read.label, query: read.query, close: () => read.close().finally(() => discard(bench)) };
  } catch (err) {
    await discard(bench);
    throw err;
  }
}

/* The source a merge reads: the one given, when it is of this server's version or no working copy would bring it
   there; else a working copy of it at this server's version, with the one given closed. upgraded: which of the two. */
export async function atThisVersion(ctx: Pick<Ctx, 'db' | 'config' | 'clock'>, merge: string, source: MergeSource, benches: Workbenches): Promise<{ source: MergeSource; upgraded: boolean }> {
  let copy: MergeSource | null;
  try {
    const ran = await ranThere(queryOf(ctx.db), source.query);
    copy = ran && (await workingCopy(ctx, merge, source, ran, benches));
  } catch (err) {
    await source.close();
    throw err;
  }
  if (!copy) return { source, upgraded: false };
  await source.close();
  return { source: copy, upgraded: true };
}

/* The name of a working copy on the leader's own Postgres: its merge's id. A machine that follows sweeps the same. */
const BENCH_NAME = new RegExp(MERGE_COPY_NAME);
/* No trigger and no foreign key acts on the rows as they are put in, no limit ends a long load, and no commit waits
   for a copy of this server's database, which holds nothing of this one. */
const LOAD_SETTINGS = '-c session_replication_role=replica -c statement_timeout=0 -c idle_in_transaction_session_timeout=0 -c synchronous_commit=local';

function benchOn(databaseUrl: string, database: string, drop: () => Promise<void>): Workbench {
  const url = sourceUrl(databaseUrl, database);
  return {
    build: async folder => {
      const pool = openPool(url, err => console.warn(`Lost a connection to a working copy: ${err.message}`), MIGRATE_NAME);
      try {
        const db = drizzle(pool);
        await db.execute(sql`CREATE SCHEMA drizzle`);
        await db.execute(sql`CREATE TABLE drizzle.__drizzle_migrations (id SERIAL PRIMARY KEY, hash text NOT NULL, created_at bigint)`);
        /* One transaction for each, so that no one transaction holds a lock on every table of every migration. */
        await applyMissingMigrations(db, { migrationsFolder: folder });
      } finally {
        await pool.end();
      }
    },
    load: async work => {
      const client = new pg.Client({ connectionString: url, application_name: 'hornhoof-merge', options: LOAD_SETTINGS });
      keepErrors(client);
      await client.connect();
      try {
        await work(async <T>(text: string, params?: unknown[]) => (await client.query(text, params)).rows as T[]);
      } finally {
        await client.end();
      }
    },
    update: async () => void (await migrateDb(url)),
    read: label => ownSource(databaseUrl, database, label),
    drop,
  };
}

/* The working copies as databases of the leader's own Postgres. */
export function postgresWorkbenches(db: Db, config: Config): Workbenches {
  const q = queryOf(db);
  /* The statement with the name quoted by the database itself; a name that is no working copy's gets none. */
  const run = async (statement: string, database: string): Promise<void> => {
    if (!BENCH_NAME.test(database)) throw new Error('This is not a working copy of a merge.');
    const [made] = await q<{ text: string }>('SELECT format($1, $2::text) AS text', [statement, database]);
    await q(made!.text);
  };
  const drop = (database: string): Promise<void> => run('DROP DATABASE IF EXISTS %I WITH (FORCE)', database);
  return {
    make: async merge => {
      if (!config.databaseUrl) throw new Error('This Hornhoof has no database address, so it cannot make a working copy.');
      const database = `hornhoof_merge_${merge.replaceAll('-', '').toLowerCase()}`;
      await drop(database);
      await run('CREATE DATABASE %I', database);
      return benchOn(config.databaseUrl, database, () => drop(database));
    },
    sweep: async () => {
      const left = await q<{ name: string }>("SELECT datname AS name FROM pg_database WHERE datname LIKE 'hornhoof_merge_%'");
      for (const { name } of left.filter(found => BENCH_NAME.test(found.name))) await drop(name);
    },
  };
}
