import { readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

/* #2455: the art intake command builds the levels, WebP files and atlases of a slice with sharp. sharp is a tool of that
   command alone: it never reaches the browser bundle or the server image (the head's condition, 08.12). */

const WEB = join(dirname(fileURLToPath(import.meta.url)), '..');
const ROOT = join(WEB, '..', '..');
const read = (path: string): string => readFileSync(join(ROOT, path), 'utf8');
const json = (path: string): Record<string, Record<string, string> | undefined> => JSON.parse(read(path));

function sourcesUnder(dir: string): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) out.push(...sourcesUnder(full));
    else if (/\.(ts|tsx|js|mjs)$/.test(name)) out.push(full);
  }
  return out;
}

/* The lines of one stage of the Dockerfile, from its FROM to the next. */
function dockerStage(name: string | null): string[] {
  const lines = read('Dockerfile').split('\n');
  const starts = lines.map((l, i) => (/^FROM /.test(l) ? i : -1)).filter(i => i >= 0);
  const at = name === null ? starts.at(-1)! : starts.find(i => new RegExp(` AS ${name}$`).test(lines[i]!))!;
  const end = starts.find(i => i > at) ?? lines.length;
  return lines.slice(at, end);
}

describe('sharp, the encoder of the art intake command, stays out of the browser and the server image', () => {
  it('is a development dependency of the web app and a dependency of nothing', () => {
    expect(json('apps/web/package.json').devDependencies?.sharp).toBeTruthy();
    for (const manifest of ['package.json', 'apps/web/package.json', 'apps/server/package.json', 'apps/node/package.json', 'packages/protocol/package.json']) {
      expect(json(manifest).dependencies?.sharp, manifest).toBeUndefined();
      expect(json(manifest).optionalDependencies?.sharp, manifest).toBeUndefined();
    }
    expect(json('apps/server/package.json').devDependencies?.sharp).toBeUndefined();
  });

  it('is marked dev in the lock file with every native part, so an install without dev dependencies leaves it out', () => {
    const packages = (JSON.parse(read('package-lock.json')) as { packages: Record<string, { dev?: boolean }> }).packages;
    const sharpParts = Object.entries(packages).filter(([path]) => /node_modules\/(sharp|@img\/sharp-)/.test(path));
    expect(sharpParts.length).toBeGreaterThan(1);
    expect(sharpParts.filter(([, p]) => p.dev !== true).map(([path]) => path)).toEqual([]);
  });

  it('is imported by no file the browser bundle is built from', () => {
    const importsSharp = /(?:from\s+|import\s*\(\s*|require\s*\(\s*)['"]sharp['"]/;
    const hits = sourcesUnder(join(WEB, 'src')).filter(f => importsSharp.test(readFileSync(f, 'utf8')));
    expect(hits.map(f => relative(ROOT, f))).toEqual([]);
  });

  it('cannot reach the server image: its modules come from a stage that installs the server without dev dependencies', () => {
    const deps = dockerStage('deps').join('\n');
    expect(deps).toMatch(/npm ci --omit=dev\b/);
    const workspaces = [...deps.matchAll(/--workspace (\S+)/g)].map(m => m[1]);
    expect(workspaces.sort()).toEqual(['apps/server', 'packages/protocol']);

    const image = dockerStage(null);
    const fromBuild = image.filter(l => /^COPY --from=build /.test(l)).map(l => l.split(/\s+/)[2]!);
    expect(fromBuild.length).toBeGreaterThan(0);
    expect(fromBuild.filter(src => !src.endsWith('/dist'))).toEqual([]);
    expect(image.some(l => /^COPY --from=deps \/app \/app$/.test(l))).toBe(true);
    /* The image's own copy of the tree leaves every installed module out. */
    expect(read('.dockerignore').split('\n')).toContain('**/node_modules');
  });
});
