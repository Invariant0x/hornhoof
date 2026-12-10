// Run from the repository with Lighthouse on PATH and a local Hornhoof instance open.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const reports = resolve(import.meta.dirname, '../../.metrics/lighthouse', new Date().toISOString().replaceAll(':', '-'));
mkdirSync(reports, { recursive: true });
const pages = {
  picker: process.env.HORNHOOF_PICKER_URL || 'http://127.0.0.1:18472/',
  install: process.env.HORNHOOF_INSTALL_URL || 'https://hornhoof.org/v2/',
};
const categories = ['performance', 'accessibility', 'best-practices', 'seo'];
let passed = true;
for (const [name, url] of Object.entries(pages)) {
  for (const profile of ['mobile', 'desktop']) {
    for (let run = 1; run <= 3; run++) {
      const stem = join(reports, [name, profile, run].join('-'));
      const args = [url, '--quiet', '--chrome-flags=--headless=new --disable-extensions --no-first-run',
        '--only-categories=' + categories.join(','), '--output=json', '--output-path=' + stem + '.json'];
      if (profile === 'desktop') args.push('--preset=desktop');
      execFileSync('lighthouse', args, { stdio: 'inherit' });
      const { categories: scores, audits, runtimeError } = JSON.parse(readFileSync(stem + '.json', 'utf8'));
      if (runtimeError) throw new Error(runtimeError.message);
      const points = categories.map(key => Math.round(scores[key].score * 100));
      console.log(name, profile, run, categories.map((key, i) => key + '=' + points[i]).join(' '));
      for (const key of categories) {
        if (name === 'install' && key === 'seo') {
          const indexing = audits['is-crawlable'];
          const explicitNoindex = indexing.score === 0 && indexing.details?.items?.some(
            item => /noindex/i.test(item.source?.snippet || item.source || ''));
          if (!explicitNoindex) throw new Error('Expected the public installer to keep its noindex directive.');
          for (const { id, weight } of scores.seo.auditRefs) {
            if (weight > 0 && id !== 'is-crawlable' && audits[id].score !== 1 &&
                audits[id].scoreDisplayMode !== 'notApplicable') {
              console.error('SEO check failed:', id); passed = false;
            }
          }
        } else if (scores[key].score === null || scores[key].score < 0.95) {
          console.error('Below 95:', name, profile, key); passed = false;
        }
      }
    }
  }
}
console.log('Reports:', reports);
if (!passed) process.exitCode = 1;
