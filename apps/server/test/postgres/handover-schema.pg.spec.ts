import { execFile, execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, it, onTestFinished } from 'vitest';
import { handoverDb, runMigrate } from '../../src/migrate.js';
import { migrateFolder, privatePostgres } from './helpers.js';

/* #2277: a machine whose copy stayed on an older schema gives up the company's data. Its updater makes a working copy of
   its database (copy_database), this build's migrate service brings that copy to the company server's schema
   (runMigrate's hand-over), the copy's tables are packed as CSV (pack_tables), and the company server loads each by the
   columns its header names into a database of its own schema (load_table). The updater's own shell functions run here,
   with docker exec running PostgreSQL's programs against the test's cluster. The migrations are the test's own: the
   second renames a column, as none of the product's does yet. */

const HANDOFF = fileURLToPath(new URL('../../../updater/lib/handoff.sh', import.meta.url));
const ITEMS = { tag: '0000_items', when: 1_700_000_000_000, sql: 'CREATE TABLE "items" ("id" integer PRIMARY KEY, "old_name" text);' };
const RENAME = { tag: '0001_rename', when: 1_700_000_100_000, sql: 'ALTER TABLE "items" RENAME COLUMN "old_name" TO "new_name";' };

function folder(prefix: string): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  onTestFinished(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

/* A build's migrations folder, as drizzle-kit writes one. */
function build(migrations: { tag: string; when: number; sql: string }[]): string {
  const dir = folder('hh-handover-build-');
  mkdirSync(join(dir, 'meta'));
  const entries = migrations.map((m, idx) => ({ idx, version: '7', when: m.when, tag: m.tag, breakpoints: true }));
  writeFileSync(join(dir, 'meta', '_journal.json'), JSON.stringify({ version: '7', dialect: 'postgresql', entries }));
  for (const m of migrations) writeFileSync(join(dir, `${m.tag}.sql`), m.sql);
  return dir;
}

/* Where PostgreSQL 17's programs are, as the warm cluster looks for them. */
function pgBin(): string {
  const found = [process.env.HH_PG_BIN, '/usr/lib/postgresql/17/bin', '/opt/homebrew/opt/postgresql@17/bin', '/usr/local/opt/postgresql@17/bin']
    .filter((dir): dir is string => Boolean(dir)).find(dir => existsSync(join(dir, 'psql')));
  return found ?? execFileSync('pg_config', ['--bindir'], { encoding: 'utf8' }).trim();
}

/* docker exec [-e NAME=VALUE]... [-i] <container> <program> <args>: the program, run here against the test's cluster as
   the user the cluster has, in place of the one of an install. */
const DOCKER = `#!/usr/bin/env bash
set -euo pipefail
[ "$1" = exec ] || exit 1
shift
while [ $# -gt 0 ]; do
  case "$1" in -e) export "$2"; shift 2 ;; -i) shift ;; *) break ;; esac
done
shift
program=$1
shift
args=()
while [ $# -gt 0 ]; do
  if [ "$1" = -U ]; then shift 2; continue; fi
  args+=("$1"); shift
done
exec "$PG_BIN/$program" "\${args[@]}"
`;

/* The cluster of a database's address, as PostgreSQL's programs read it from their environment. */
function clusterOf(url: string): Record<string, string> {
  const at = new URL(url);
  return { PGHOST: at.searchParams.get('host') ?? at.hostname, PGPORT: at.port || '5432', PGUSER: decodeURIComponent(at.username), PGPASSWORD: decodeURIComponent(at.password) };
}

/* One of the updater's functions, as it runs them, with its exit code. */
function updater(url: string, call: string[], env: Record<string, string> = {}): Promise<number> {
  const tools = folder('hh-handover-tools-');
  writeFileSync(join(tools, 'docker'), DOCKER, { mode: 0o755 });
  /* The working copy goes by a name of the test's own on the shared cluster. */
  const script = 'set -euo pipefail; source "$0"; HANDOVER_DB=${TEST_HANDOVER_DB:-$HANDOVER_DB}; "$@"';
  return new Promise(done => {
    execFile('bash', ['-c', script, HANDOFF, ...call], { env: { ...process.env, ...clusterOf(url), ...env, PG_BIN: pgBin(), PATH: `${tools}:${process.env.PATH}` }, encoding: 'buffer', maxBuffer: 64 << 20 },
      error => done(error ? Number(error.code ?? 1) : 0));
  });
}

const databaseUrl = (url: string, name: string): string => {
  const at = new URL(url);
  at.pathname = `/${name}`;
  return at.toString();
};

it('reaches the company server with the values of a column renamed since, and the machine keeps its database as it was', async () => {
  const machine = await privatePostgres({ migrate: false });
  await migrateFolder(machine, build([ITEMS]));
  await machine.admin.query(`INSERT INTO items (id, old_name) VALUES (1, 'kept'), (2, 'also kept')`);
  const now = build([ITEMS, RENAME]);
  const leader = await privatePostgres({ migrate: false });
  await migrateFolder(leader, now);
  const copy = `${machine.name}_handover`;
  machine.cleanup(() => machine.admin.query(`DROP DATABASE IF EXISTS "${copy}" WITH (FORCE)`));

  /* The working copy, then this build's migrate service on it alone, though the machine keeps a copy. */
  const copied = await updater(machine.url, ['copy_database', 'db', machine.name], { TEST_HANDOVER_DB: copy });
  const control = folder('hh-handover-control-');
  writeFileSync(join(control, 'replica.json'), '{}');
  const lines: string[] = [];
  const env = { DATABASE_URL: machine.url, HORNHOOF_CONTROL_DIR: control, HORNHOOF_UPLOAD_MIGRATIONS: '2' };
  const migrated = await runMigrate(env, line => lines.push(line), (_url, migrations) => handoverDb(databaseUrl(machine.url, copy), migrations), now);
  /* Its table as CSV with its header, and that loaded into the company server's database by the columns it names. */
  const packed = folder('hh-handover-packed-');
  const tables = await updater(machine.url, ['pack_tables', 'db', copy, packed, 'public.items']);
  const columns = (await leader.admin.query<{ name: string }>("SELECT 'public.items.' || column_name AS name FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'items' ORDER BY 1")).rows.map(row => row.name).join('\n');
  const loaded = await updater(leader.url, ['load_table', leader.name, join(packed, 'public.items.csv'), 'public.items', columns], { DBC: 'db' });

  expect({ copied, migrated, lines, tables, loaded }).toEqual({ copied: 0, migrated: 0, lines: ["The working copy is at the company server's schema: 2 migrations."], tables: 0, loaded: 0 });
  expect((await leader.admin.query('SELECT id, new_name FROM items ORDER BY id')).rows).toEqual([{ id: 1, new_name: 'kept' }, { id: 2, new_name: 'also kept' }]);
  expect((await machine.admin.query('SELECT id, old_name FROM items ORDER BY id')).rows).toEqual([{ id: 1, old_name: 'kept' }, { id: 2, old_name: 'also kept' }]);
});
