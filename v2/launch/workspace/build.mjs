import { build } from 'esbuild';
import { cpSync, mkdirSync, writeFileSync, readdirSync, renameSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { acceptPackArt } from '../../../apps/web/scripts/world-art-accept.ts';
import { buildArtIndexFromFolder } from '../../../apps/web/world-art-index.config.ts';

export function bundle(entry, outfile, external = []) {
  return build({
    entryPoints: [entry],
    outfile,
    external,
    bundle: true,
    format: 'esm',
    target: 'es2022',
    minify: true,
    legalComments: 'eof',
  });
}

export function prepareRuntimeArt(folder, files, artRoot, id, textures) {
  mkdirSync(folder, { recursive: true });
  for (const [to, from] of Object.entries(files))
    cpSync(join(artRoot, from), join(folder, to), {
      recursive: true,
      filter: (src) => !src.endsWith('.md') && !src.endsWith('/samples'),
    });
  for (const [directory, names] of Object.entries(textures || {})) {
    const dir = join(folder, directory);
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (!entry.isFile() || !entry.name.endsWith('.png')) continue;
      const file = join(dir, entry.name);
      if (!names.includes(entry.name)) {
        rmSync(file);
        continue;
      }
      const resized = file + '.small.png';
      execFileSync('ffmpeg', [
        '-y',
        '-loglevel',
        'error',
        '-i',
        file,
        '-vf',
        'scale=512:512',
        '-frames:v',
        '1',
        resized,
      ]);
      renameSync(resized, file);
    }
  }
  const index = buildArtIndexFromFolder(folder, id);
  const { index: accepted } = acceptPackArt(id, index);
  writeFileSync(join(folder, 'art-index.json'), JSON.stringify(accepted));
}
