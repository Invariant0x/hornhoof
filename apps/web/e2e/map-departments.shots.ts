import { createHash } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import { serveApi } from './api';
import { departmentsCompany } from './map-departments-api';
import { still } from './map-overlay-view';

/* #2477: the company map with three marketing departments and with fifty, as the map opens and with everything shown, for
   the pictures before and after the map shows a department of the company as a group of its own. They go to SHOTS_DIR, else
   beside this test's results, named by STAGE (before by default); each line SHOT names one and its sha256. */
const SHOTS = process.env.SHOTS_DIR ?? fileURLToPath(new URL('results/map-departments-shots', import.meta.url));
const STAGE = process.env.SHOTS_STAGE ?? 'before';
const COUNTS = [3, 50];
type Look = { lang: 'en' | 'ru'; skin: 'cyberpunk' | 'light'; width: number; all: boolean };
const LOOKS: Look[] = [
  { lang: 'en', skin: 'cyberpunk', width: 1440, all: false },
  { lang: 'en', skin: 'cyberpunk', width: 1440, all: true },
  { lang: 'ru', skin: 'light', width: 1440, all: false },
  { lang: 'ru', skin: 'light', width: 1440, all: true },
  { lang: 'en', skin: 'cyberpunk', width: 375, all: true },
];
const named = (count: number, { lang, skin, width, all }: Look) => `${STAGE}-${count}-${lang}-${skin}-${width}-${all ? 'all' : 'open'}`;

async function opened(page: Page, count: number, look: Look) {
  await page.setViewportSize({ width: look.width, height: 900 });
  await page.addInitScript(({ lang, skin }) => {
    localStorage.setItem('hh-lang', lang);
    localStorage.setItem('hh-theme', skin);
  }, look);
  await serveApi(page);
  const company = departmentsCompany(count);
  await page.route('**/api/org', route => route.fulfill({ json: company }));
  await page.goto('/');
  await expect(page.locator('.map .dept')).toHaveCount(company.departments.length);
  await page.evaluate(async () => { await document.fonts.ready; });
  await still(page);
  if (look.all) {
    await page.getByRole('button', { name: DICTIONARIES[look.lang].map.showAll }).click();
    await still(page);
  }
}

for (const count of COUNTS) for (const look of LOOKS) {
  const name = named(count, look);
  test(`shot ${name}`, async ({ page }) => {
    await opened(page, count, look);
    const png = await page.screenshot({ animations: 'disabled' });
    mkdirSync(SHOTS, { recursive: true });
    writeFileSync(join(SHOTS, `${name}.png`), png);
    console.log(`SHOT ${name}.png sha256=${createHash('sha256').update(png).digest('hex')}`);
  });
}
