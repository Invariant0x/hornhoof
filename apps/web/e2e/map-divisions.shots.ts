import { createHash } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import { ME, serveApi } from './api';
import { divisionsCompany } from './divisions-api';
import { still } from './map-overlay-view';

/* #2477: the company map with three marketing departments and with fifty, as the map opens and with everything shown, for
   the pictures before and after the map shows them as a division of their own, and the map of a person who runs some of
   them, whose cards glow. They go to SHOTS_DIR, else beside this test's results, named by STAGE (before by default); each
   line SHOT names one and its sha256. No two cards of the map stand on each other. */
const SHOTS = process.env.SHOTS_DIR ?? fileURLToPath(new URL('results/map-divisions-shots', import.meta.url));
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
const named = (count: number, { lang, skin, width, all }: Look, who = '') => `${STAGE}-${count}${who}-${lang}-${skin}-${width}-${all ? 'all' : 'open'}`;
/* The first runner of the marketing functions, signed in, for the glow of their own cards. */
const RUNNER = { ...ME, person: { ...ME.person, id: 'p100', name: 'Runner 1', title: 'Manager', scopeKind: 'listed' as const, isOwner: false } };

async function opened(page: Page, count: number, look: Look, me = ME) {
  await page.setViewportSize({ width: look.width, height: 900 });
  await page.addInitScript(({ lang, skin }) => {
    localStorage.setItem('hh-lang', lang);
    localStorage.setItem('hh-theme', skin);
  }, look);
  await serveApi(page);
  const company = divisionsCompany(count);
  await page.route('**/api/org', route => route.fulfill({ json: company }));
  await page.route('**/api/me', route => route.fulfill({ json: me }));
  await page.goto('/');
  await expect(page.locator('.map .dept')).toHaveCount(company.departments.length);
  await page.evaluate(async () => { await document.fonts.ready; });
  await still(page);
  if (look.all) {
    await page.getByRole('button', { name: DICTIONARIES[look.lang].map.showAll }).click();
    await still(page);
  }
}

/* Pairs of cards whose boxes on the screen overlap by more than half a pixel each way. */
async function overlapping(page: Page): Promise<string[]> {
  const boxes = await page.locator('.map .dept').evaluateAll(cards => cards.map(c => c.getBoundingClientRect().toJSON() as DOMRect));
  const over = (a: DOMRect, b: DOMRect) => Math.min(Math.min(a.right, b.right) - Math.max(a.left, b.left), Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top)) > 0.5;
  return boxes.flatMap((a, i) => boxes.slice(i + 1).flatMap((b, k) => (over(a, b) ? [`card ${i + 1} on card ${i + k + 2}`] : [])));
}

async function shoot(page: Page, name: string) {
  expect(await overlapping(page)).toEqual([]);
  const png = await page.screenshot({ animations: 'disabled' });
  mkdirSync(SHOTS, { recursive: true });
  writeFileSync(join(SHOTS, `${name}.png`), png);
  console.log(`SHOT ${name}.png sha256=${createHash('sha256').update(png).digest('hex')}`);
}

for (const count of COUNTS) {
  for (const look of LOOKS) {
    const name = named(count, look);
    test(`shot ${name}`, async ({ page }) => {
      await opened(page, count, look);
      await shoot(page, name);
    });
  }
  const own = LOOKS[0]!;
  test(`shot ${named(count, own, '-mine')}`, async ({ page }) => {
    await opened(page, count, own, RUNNER);
    await shoot(page, named(count, own, '-mine'));
  });
}
