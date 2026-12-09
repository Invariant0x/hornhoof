import { existsSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { readMigrationFiles } from 'drizzle-orm/migrator';
import { MIGRATE_NAME, MIGRATIONS, migrateDb, openPool } from './db/client.js';
import { loggable } from './errors.js';

/* A drizzle error only says which query failed; the reason is in the innermost cause, or its code when it has no message (a connect to localhost on two addresses). Both pass through loggable, which
   masks any password written into an address. */
function reasonOf(err: unknown): string {
  const messages: string[] = [];
  for (let step: Record<string, unknown> | undefined = loggable(err); step; step = step.cause as Record<string, unknown> | undefined) {
    const said = step.message || step.code;
    if (said) messages.push(String(said));
  }
  return [messages[0], messages.length > 1 ? messages[messages.length - 1] : undefined].filter(Boolean).join(': ');
}

/* The marker a keeper leaves in the control folder of a machine that keeps a copy; its name is the keeper's to change. */
const REPLICA_FILE = 'replica.json';
const FOLLOWS = 'This machine keeps a copy; its schema comes from the company server.';

/* A copy's schema is the company server's, brought over when the copy is made, and its own migrations would part the
   two. So where the marker is, nothing is run, and that counts as done: the app that waits for this service starts. */
export async function migrateOrFollow(env: NodeJS.ProcessEnv, run: () => Promise<void>, print: (line: string) => void): Promise<'migrated' | 'follows'> {
  if (existsSync(join(env.HORNHOOF_CONTROL_DIR || '/control', REPLICA_FILE))) {
    print(FOLLOWS);
    return 'follows';
  }
  await run();
  return 'migrated';
}

/* Brings the database up to this build and says so in one line. Nothing else starts the migrations, so the app and the
   keeper open the database knowing the schema is already there. */
export async function runMigrate(env: NodeJS.ProcessEnv, print: (line: string) => void, open: (url: string, folder: string) => HandoverDb = handoverDb, folder?: string): Promise<number> {
  if (!env.DATABASE_URL) {
    print('DATABASE_URL is not set.');
    return 1;
  }
  const url = env.DATABASE_URL;
  if (env[HANDOVER_WANTS] !== undefined) {
    const migrations = folder ?? MIGRATIONS;
    return handOver(env[HANDOVER_WANTS], open(databaseAt(url, HANDOVER_DATABASE), migrations), migrations, print);
  }
  try {
    await migrateOrFollow(env, async () => print(`The database is up to this build: ${await migrateDb(url)} migrations.`), print);
    return 0;
  } catch (err) {
    print(`Could not bring the database up to this build: ${reasonOf(err)}`);
    return 1;
  }
}

/* A machine that gives up the company's data packs its database at the company server's schema, as the leader loads it
   into a database of its own schema and a column renamed since would come back empty there (#2277). Its updater makes a
   working copy of the database, and asks this service, with HORNHOOF_UPLOAD_MIGRATIONS the count of the leader's
   migrations, to run this build's migrations on that copy alone, though the machine keeps a copy: the database itself
   stays as it was until the leader has what it gives loaded and merged. */
export const HANDOVER_WANTS = 'HORNHOOF_UPLOAD_MIGRATIONS';
export const HANDOVER_DATABASE = 'hornhoof_handover';

/* The working copy as a hand-over reads and migrates it: the migrations it has, by the time of each as drizzle records
   it, which is how the app tells one applied; and this build's run on it, which gives the count it has after. */
export type HandoverDb = { applied(): Promise<number[]>; migrate(): Promise<number> };

/* Why this build does not bring the working copy to the leader's schema, or null once it did. The count is only a first
   look: the updater runs this only on the leader's own build, and the copy's history has to be this build's, each
   migration it has one this build has too. Until both hold, nothing is written and the machine waits for its update. */
export async function migrateForHandover(want: number, build: readonly number[], db: HandoverDb): Promise<string | null> {
  if (build.length !== want) return `This build has ${build.length} migrations and the company server's schema ${want}: this machine waits for its update to the company server's build before it gives what it holds.`;
  const known = new Set(build);
  if ((await db.applied()).some(at => !known.has(at))) return "This machine's database has migrations this build does not have: it waits for an update that has them before it gives what it holds.";
  const n = await db.migrate();
  return n === want ? null : `This build's migrations brought the working copy to ${n} migrations, not the company server's ${want}.`;
}

/* The hand-over's run, said in one line: 0 once the working copy is at the leader's schema, 3 while this machine waits
   for its update, 1 when it failed. */
async function handOver(wanted: string | undefined, db: HandoverDb, folder: string, print: (line: string) => void): Promise<number> {
  if (!wanted || !/^[1-9][0-9]{0,5}$/.test(wanted)) {
    print("The count of the company server's migrations is no number.");
    return 1;
  }
  try {
    const why = await migrateForHandover(Number(wanted), readMigrationFiles({ migrationsFolder: folder }).map(m => m.folderMillis), db);
    print(why ?? `The working copy is at the company server's schema: ${wanted} migrations.`);
    return why ? 3 : 0;
  } catch (err) {
    print(`Could not bring the working copy to the company server's schema: ${reasonOf(err)}`);
    return 1;
  }
}

/* The same server's database of that name. */
const databaseAt = (url: string, name: string): string => {
  const at = new URL(url);
  at.pathname = `/${name}`;
  return at.toString();
};

export const handoverDb = (url: string, folder: string): HandoverDb => ({
  async applied() {
    const pool = openPool(url, err => console.warn(`Lost a connection to the working copy: ${err.message}`), MIGRATE_NAME);
    try {
      const { rows } = await pool.query<{ at: string }>('SELECT created_at AS at FROM drizzle.__drizzle_migrations');
      return rows.map(row => Number(row.at));
    } finally {
      await pool.end();
    }
  },
  migrate: () => migrateDb(url, folder),
});

/* Where a keeper runs, the migrate service has brought the database up before the app starts. An app started alone, as
   the image run by hand is, has nobody to do that for it, so it does it itself, as it did before there was a keeper. */
export async function migrateWhenAlone(config: { keeper: boolean }, url: string, migrate: (url: string) => Promise<unknown> = migrateDb): Promise<void> {
  if (!config.keeper) await migrate(url);
}

const entry = process.argv[1] ? realpathSync(process.argv[1]) : '';
if (entry === fileURLToPath(import.meta.url)) {
  process.exit(await runMigrate(process.env, line => console.log(line)));
}
