import { cpSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { loadTemplates } from '../src/modules/templates/load.js';
import { tempFolderSync } from './temp-folder.js';

/* A division's template (#2470): its departments, each from a department's template with some of its roles, its project
   manager and its pipeline of stages with the links forward and back, in templates/divisions, its words in the locale
   files (#2484). */

const TEMPLATES = fileURLToPath(new URL('../../../templates', import.meta.url));
const templates = loadTemplates(TEMPLATES);

/* The templates copied, with marketing's division file changed, to see what the loader refuses. */
function withMarketing(change: (text: string) => string): () => unknown {
  const dir = tempFolderSync('division-templates-');
  cpSync(TEMPLATES, dir, { recursive: true });
  const file = join(dir, 'divisions', 'marketing.md');
  writeFileSync(file, change(readFileSync(file, 'utf8')));
  return () => loadTemplates(dir);
}

describe('division templates (#2484)', () => {
  it('reads marketing: content, video production and management, the project manager and the campaign', () => {
    const marketing = templates.divisions.get('marketing')!;
    expect(marketing).toMatchObject({ key: 'marketing', manager: 'DIV-PRJ', title: { en: 'Marketing', ru: 'Маркетинг' } });
    expect(marketing.departments).toEqual([
      { key: 'content', template: 'marketing', name: 'Content', roles: ['MKT-HEAD', 'MKT-WRITE', 'MKT-EDIT', 'MKT-SOCIAL', 'MKT-SEO'] },
      { key: 'video', template: 'video_production', name: 'Video production', roles: null },
      { key: 'management', template: 'marketing', name: 'Management', roles: ['MKT-HEAD', 'MKT-PM'] },
    ]);
    const [campaign] = marketing.pipelines;
    expect(campaign).toMatchObject({ key: 'campaign', name: 'Campaign', isDefault: true });
    expect(campaign!.stages.map(s => [s.key, s.department])).toEqual([['brief', 'management'], ['text', 'content'], ['video', 'video'], ['publish', 'content']]);
    expect(campaign!.links).toEqual([
      { from: 'brief', to: 'text', kind: 'next' },
      { from: 'text', to: 'video', kind: 'next' },
      { from: 'text', to: 'publish', kind: 'next' },
      { from: 'video', to: 'publish', kind: 'next' },
      { from: 'video', to: 'text', kind: 'return' },
    ]);
  });

  it('keeps division templates apart from the department templates, which it only names', () => {
    expect(templates.roles.has('DIV-PRJ')).toBe(false);
    expect(templates.catalogs.has('marketing' as never)).toBe(true);
    expect([...templates.divisions.keys()]).toEqual(['marketing']);
  });

  it('refuses a division whose department takes a role of another template, or leaves its head out', () => {
    expect(withMarketing(t => t.replace('MKT-SEO]', 'MKT-SEO, VID-EDIT]'))).toThrow(/VID-EDIT is not a role of marketing/);
    expect(withMarketing(t => t.replace('roles: [MKT-HEAD, MKT-PM]', 'roles: [MKT-PM]'))).toThrow(/management leaves out MKT-HEAD, the head of marketing/);
  });

  it('refuses a stage of no department of the division, and a link to no stage or to the stage itself', () => {
    expect(withMarketing(t => t.replace('department: management', 'department: sales'))).toThrow(/brief is in sales, which is no department of marketing/);
    expect(withMarketing(t => t.replace('{ from: video, to: text, kind: return }', '{ from: video, to: edit, kind: return }'))).toThrow(/campaign links video to edit, which is no stage of it/);
    expect(withMarketing(t => t.replace('{ from: video, to: text, kind: return }', '{ from: video, to: video, kind: return }'))).toThrow(/campaign links video to itself/);
  });

  it('refuses a manager that is no project manager role, and a default pipeline that is not there', () => {
    expect(withMarketing(t => t.replace('manager: DIV-PRJ', 'manager: MKT-PM'))).toThrow(/MKT-PM is no project manager role/);
    expect(withMarketing(t => t.replace('default: campaign', 'default: launch'))).toThrow(/default launch is none of its pipelines/);
  });

  it('refuses a division whose words are missing from the English locale file', () => {
    const dir = tempFolderSync('division-templates-');
    cpSync(TEMPLATES, dir, { recursive: true });
    const en = join(dir, 'locales', 'en.yaml');
    writeFileSync(en, readFileSync(en, 'utf8').replace(/\ndivisions:\n {2}marketing:\n(?: {4}.*\n){2}/, '\n'));
    expect(() => loadTemplates(dir)).toThrow(/marketing has no en name and description/);
  });
});
