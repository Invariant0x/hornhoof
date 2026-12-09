import pg from 'pg';
import { keepErrors } from '../../db/confirm.js';
import { MERGE_COPY_NAME } from '../keeper/copy.js';
import type { Query } from './facts.js';
import { sourceUrl } from './source.js';

/* The one session that goes past the fence outside the keeper, so the lint of the fences names this file alone for it.
   A working copy of a merge is a database of its own on the leader's Postgres, named by its merge and dropped after it:
   no copy follows it, it holds nothing of the company's database, and only the merge reads it. Its rows go in as the old
   database held them, so no trigger and no foreign key acts on them, no limit ends a long load, and no commit waits for
   a copy of this server's database, which holds nothing of this one. A database that is no working copy is refused
   before any connection. */
const LOAD_SETTINGS = '-c session_replication_role=replica -c statement_timeout=0 -c idle_in_transaction_session_timeout=0 -c synchronous_commit=local';
const WORKING_COPY = new RegExp(MERGE_COPY_NAME);

export async function loadWorkingCopy(databaseUrl: string, database: string, work: (query: Query) => Promise<unknown>): Promise<void> {
  if (!WORKING_COPY.test(database)) throw new Error('This is not a working copy of a merge.');
  const client = new pg.Client({ connectionString: sourceUrl(databaseUrl, database), application_name: 'hornhoof-merge', options: LOAD_SETTINGS });
  keepErrors(client);
  await client.connect();
  try {
    await work(async <T>(text: string, params?: unknown[]) => (await client.query(text, params)).rows as T[]);
  } finally {
    await client.end();
  }
}
