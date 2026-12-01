/* Builds the PGlite template a machine keeps for the server's tests (#2091), as .hornhoof/warm-services.json declares it:
   once for each digest of the migrations and what they run on, into {state}/pglite/{digest}. It holds the migrated dump with
   its READY.json (prepare-environment.ts), the description of that dump the test databases read, and the dump of a database
   just made by initdb for the migration tests. Every run reads them in place (global-setup.ts, global-initdb.ts), so no run
   makes its own; a piece marks the one it reads ({state}/pieces, pglite.mjs). Usage: pglite-build.ts BUILDS DIGEST, run
   from apps/server. */
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { PGlite } from '@electric-sql/pglite';
import { initdbDump } from '../global-initdb.js';
import { databaseMetadata, encodeDatabaseMetadata } from '../helpers-db-metadata.js';
import { preparePgliteTemplate } from '../prepare-environment.js';

/* The builds of other digests a machine keeps: a worktree on an older branch may still read one. */
const KEPT = 4;
const DIGEST = /^[0-9a-f]{16,128}$/;

async function metadataOf(dump: Buffer): Promise<string> {
  const client = new PGlite({ loadDataDir: new Blob([dump]) });
  try {
    await client.waitReady;
    return await encodeDatabaseMetadata(await databaseMetadata(client), dump);
  } finally { await client.close(); }
}

/* A mark a run's drop takes away as it is read marks nothing. */
function marked(mark: string): string[] {
  try { return [readFileSync(mark, 'utf8')]; }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return [];
    throw error;
  }
}

/* The digests the pieces of runs mark now. */
function heldBy(pieces: string): Set<string> {
  if (!existsSync(pieces)) return new Set();
  return new Set(readdirSync(pieces).flatMap(name => marked(join(pieces, name))));
}

/* Takes a template away unless a piece holds it. Moved aside first: a piece that marks it meanwhile either finds it gone,
   or is seen here and gets it back. */
function takeAway(template: string, held: () => boolean): void {
  const aside = `${template}.old-${process.pid}`;
  try { renameSync(template, aside); }
  catch (error) {
    /* The clean-up of another build took it. */
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return;
    throw error;
  }
  if (held() && !existsSync(template)) renameSync(aside, template);
  else rmSync(aside, { recursive: true, force: true });
}

/* Of the builds no piece holds, those used longest ago beyond KEPT go; the one just made stays whatever its age. */
export function prune(builds: string, made: string, held: () => Set<string> = () => heldBy(join(builds, '..', 'pieces'))): void {
  const kept = held().add(made);
  const others = readdirSync(builds).filter(name => DIGEST.test(name) && !kept.has(name))
    .map(name => ({ name, at: statSync(join(builds, name), { throwIfNoEntry: false })?.mtimeMs ?? 0 })).sort((a, b) => b.at - a.at);
  for (const { name } of others.slice(KEPT)) takeAway(join(builds, name), () => held().has(name));
}

/* Moves a build in whole. One another build moved in meanwhile stays, as a run may be reading it; what is left of one that
   never became whole goes. */
function moveIn(part: string, output: string): void {
  if (!existsSync(join(output, 'READY.json'))) rmSync(output, { recursive: true, force: true });
  try { renameSync(part, output); }
  catch (error) {
    if (!['EEXIST', 'ENOTEMPTY'].includes((error as NodeJS.ErrnoException).code ?? '')) throw error;
    rmSync(part, { recursive: true, force: true });
  }
}

export async function buildTemplate(builds: string, digest: string): Promise<string> {
  if (!DIGEST.test(digest)) throw new Error(`Not a digest: ${digest}.`);
  const output = join(builds, digest);
  if (existsSync(join(output, 'READY.json'))) return output;
  mkdirSync(builds, { recursive: true, mode: 0o700 });
  /* Made aside and moved in whole, so a run never reads half a template. */
  const part = `${output}.part-${process.pid}`;
  rmSync(part, { recursive: true, force: true });
  try {
    await preparePgliteTemplate(part);
    writeFileSync(join(part, 'metadata.json'), await metadataOf(readFileSync(join(part, 'migrated.tar'))));
    writeFileSync(join(part, 'initdb.tar'), await initdbDump());
    moveIn(part, output);
  } catch (error) {
    rmSync(part, { recursive: true, force: true });
    throw error;
  }
  prune(builds, digest);
  return output;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const [builds, digest] = process.argv.slice(2);
  if (!builds || !digest) throw new Error('Usage: pglite-build.ts BUILDS DIGEST');
  await buildTemplate(resolve(builds), digest);
}
