import { readMigrationFiles } from 'drizzle-orm/migrator';
import { MIGRATIONS } from '../../db/client.js';
import type { Sql } from './lease-store.js';
import { lsnAtOrPast } from './sql-words.js';

let release: { stamp: string; hash: string }[] | undefined;

/* Read the database that will serve traffic. A copy order and a saved count
   describe the intended schema and can both outlive the database they described. */
export async function verifyReplicaSchema(sql: Sql): Promise<void> {
  release ??= readMigrationFiles({ migrationsFolder: MIGRATIONS })
    .map(m => ({ stamp: String(m.folderMillis), hash: m.hash }))
    .sort((a, b) => Number(a.stamp) - Number(b.stamp) || a.hash.localeCompare(b.hash));
  const expected = release;
  const { rows } = await sql.query<{ stamp: string; hash: string }>(
    'SELECT created_at::text AS stamp, hash FROM drizzle.__drizzle_migrations ORDER BY created_at, hash');
  if (rows.length !== expected.length || rows.some((row, i) => row.stamp !== expected[i]!.stamp || row.hash !== expected[i]!.hash)) {
    throw new Error(`The replica migration journal does not match this release (${rows.length} recorded, ${expected.length} expected).`);
  }
  /* The account lookup must also be readable when the journal claims success. */
  await sql.query('SELECT id, name, theme FROM public.companies LIMIT 0');
}

/* Capture a position before a published transaction commits. Even an idle
   subscriber can advance its durable replication origin across this boundary. */
export async function replicatedBoundary(sql: Sql): Promise<string> {
  const { rows } = await sql.query<{ lsn: string }>(
    'INSERT INTO net.pulse (at) VALUES (clock_timestamp()) ON CONFLICT (id) DO UPDATE SET at = excluded.at RETURNING pg_current_wal_insert_lsn()::text AS lsn');
  const lsn = rows[0]?.lsn;
  if (!lsn || !lsnAtOrPast(lsn, '0/1')) throw new Error('The leader could not establish a replication boundary.');
  return lsn;
}

export async function verifyReplica(sql: Sql, progress: () => Promise<string | null>, required: string | null, ownerAcceptedLoss: boolean): Promise<void> {
  await verifyReplicaSchema(sql);
  if (ownerAcceptedLoss) return;
  const applied = await progress();
  if (!required || !applied || !lsnAtOrPast(required, '0/1') || !lsnAtOrPast(applied, required)) {
    throw new Error(`The replica has no proof of replication through ${required ?? 'the leader boundary'} (durably applied: ${applied ?? 'unknown'}).`);
  }
}
