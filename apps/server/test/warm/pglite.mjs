#!/usr/bin/env node
/* The pieces of the machine's PGlite template for the server's tests (#2091), as .hornhoof/warm-services.json declares it.
   The template is only files, built once for each digest (pglite-build.ts), and every run reads them in place: a run's piece
   is the path to them and a mark that it reads them, which keeps the clean-up of a later build from taking them away
   (#2242). Nothing is built here: a template that is gone fails the piece, and the node builds it again under the build's
   lock and time. Run from apps/server: pglite.mjs create|drop|list STATE [DIGEST PIECE]. */
import { existsSync, mkdirSync, readdirSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [what, state, digest, piece] = process.argv.slice(2);
const builds = join(state ?? '', 'pglite'), pieces = join(state ?? '', 'pieces');

/* The mark of the run's piece: its file, which holds the digest of the template it reads. */
function mark() {
  if (!/^hh_[0-9a-f]{12}$/.test(piece ?? '')) throw new Error(`Not a piece: ${piece}.`);
  return join(pieces, piece);
}

switch (what) {
  case 'create': {
    const at = mark();
    if (!/^[0-9a-f]{16,128}$/.test(digest ?? '')) throw new Error(`Not a digest: ${digest}.`);
    const template = join(builds, digest);
    mkdirSync(pieces, { recursive: true, mode: 0o700 });
    /* Marked before it is looked for: a clean-up taking it away at this moment sees the mark and puts it back. */
    writeFileSync(at, digest, { mode: 0o600 });
    if (!existsSync(join(template, 'READY.json'))) {
      rmSync(at, { force: true });
      throw new Error(`The PGlite template ${digest} is gone.`);
    }
    /* The clean-up keeps the templates used last. */
    utimesSync(template, new Date(), new Date());
    process.stdout.write(`HH_PGLITE_TEMPLATE=${template}\n`);
    break;
  }
  case 'drop':
    rmSync(mark(), { force: true });
    break;
  case 'list':
    if (existsSync(pieces)) for (const name of readdirSync(pieces)) process.stdout.write(`${name}\n`);
    break;
  default:
    throw new Error('Usage: pglite.mjs create|drop|list STATE [DIGEST PIECE]');
}
