import { copyFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';
import type { ShippedLanguage } from '../src/i18n';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import type { BuiltinSkinId } from '../src/skins/registry';
import type { TaskLine, TurnPage, TurnView } from '../src/types';
import { serveApi, TASKS } from './api';

/* #2437: Turns and releases with the open turn of Development past its deadline: the task that releases it, why the release
   waits, as its CI is red, with a link to the check, and its thousand goals a page at a time. Made-up work, times and checks;
   every answer of the server is the test's own. Chromium leaves its pictures in HH_2437_SHOTS where that is set. */
const SHOTS = process.env.HH_2437_SHOTS;
const NOW = Date.parse('2026-12-08T12:00:00.000Z');
const RUN = 'https://ci.example.test/acme/shop/runs/2437';
const TOTAL = 1000;

const TURN: TurnView = {
  id: 'u3', number: 3, title: 'Payments', goal: 'Take card payments in the shop.', status: 'open', version: null, commit: null, baseVersion: 'v1.2.0',
  departmentId: 'd2', releases: true, messages: [], taskId: null, startedAt: '2026-12-06T07:00:00.000Z', openedAt: '2026-12-06T07:00:00.000Z', closedAt: null,
  tasks: { total: TOTAL, done: TOTAL },
  deadline: {
    at: '2026-12-08T07:00:00.000Z', hours: 48, passed: true, task: { id: 't1', number: 1, status: 'working' },
    ci: { commit: 'b'.repeat(40), state: 'red', check: 'unit tests', url: RUN, line: 'CI is red.', at: '2026-12-08T11:55:00.000Z' },
  },
};
const goal = (number: number): TaskLine => ({ ...TASKS[0]!, id: `g${number}`, number, title: `Accepted change ${number}`, status: 'done', turn: 3, turnId: 'u3', parentId: null });
/* The page of goals before the one numbered before, fifty at a time, the newest first. */
function pageOf(before: number | null): TurnPage {
  const top = before === null ? 2000 + TOTAL - 1 : before - 1;
  const tasks = Array.from({ length: 50 }, (_, i) => goal(top - i));
  return { tasks, next: tasks.at(-1)!.number > 2000 ? tasks.at(-1)!.number : null, total: TOTAL };
}

type Look = { lang: ShippedLanguage; skin: BuiltinSkinId; width: number };
const LOOKS: Look[] = (['en', 'ru'] as const).flatMap(lang => (['light', 'cyberpunk'] as const).flatMap(skin => [375, 1440].map(width => ({ lang, skin, width }))));

async function opened(page: Page, look: Look): Promise<{ next: Locator; errors: string[] }> {
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text()); });
  await page.setViewportSize({ width: look.width, height: 900 });
  await page.addInitScript(({ lang, skin }) => { localStorage.setItem('hh-lang', lang); localStorage.setItem('hh-theme', skin); }, look);
  await page.clock.setFixedTime(NOW);
  await serveApi(page);
  await page.route(url => url.pathname === '/api/turns', route => route.fulfill({ json: { turns: [TURN] } }));
  await page.route(url => url.pathname === '/api/turns/u3/tasks', route => {
    const before = new URL(route.request().url()).searchParams.get('before');
    return route.fulfill({ json: pageOf(before === null ? null : Number(before)) });
  });
  await page.route(url => url.pathname === '/api/tasks' && url.searchParams.get('status') === 'all', route => route.fulfill({ json: { tasks: TASKS.slice(1, 3) } }));
  await page.goto('/tasks?show=turns');
  const t = DICTIONARIES[look.lang];
  const next = page.getByRole('region', { name: t.tasks.board.preparing(3, 'v1.2.0') });
  await expect(next).toBeVisible();
  await page.evaluate(async () => { await document.fonts.ready; });
  return { next, errors };
}

/* What breaks a block as drawn: a piece out of it, words cut or ended in dots, a page wider than its window. */
function broken(view: Locator): Promise<string[]> {
  return view.evaluate(root => {
    const out: string[] = [];
    const frame = root.getBoundingClientRect();
    for (const el of root.querySelectorAll('*')) {
      const r = el.getBoundingClientRect();
      const s = getComputedStyle(el);
      const name = `${el.tagName.toLowerCase()} "${(el.textContent ?? '').trim().slice(0, 40)}"`;
      if (r.width && (r.left < frame.left - 0.5 || r.right > frame.right + 0.5)) out.push(`${name} stands out of its block`);
      if (s.textOverflow === 'ellipsis') out.push(`${name} ends its words in dots`);
      if (el.scrollWidth > el.clientWidth + 1 && s.overflowX !== 'visible') out.push(`${name} is cut`);
    }
    if (document.documentElement.scrollWidth > innerWidth) out.push(`the page is ${document.documentElement.scrollWidth}px wide in ${innerWidth}`);
    return out;
  });
}

const named = ({ lang, skin, width }: Look) => `${lang}-${skin}-${width}`;

for (const look of LOOKS) {
  test(`says why a turn past its deadline is not released yet, and pages its goals, in ${named(look)}`, async ({ page, browserName }, info) => {
    const t = DICTIONARIES[look.lang];
    const d = t.tasks.board.deadline;
    const { next, errors } = await opened(page, look);
    const deadline = next.locator('.turn-deadline');
    await expect(deadline).toContainText(d.ciRed('unit tests', 'bbbbbbbb'));
    await expect(deadline.getByRole('button', { name: d.task(1) })).toBeVisible();
    await expect(deadline.getByRole('link', { name: d.ciLink })).toHaveAttribute('href', RUN);
    const goals = next.locator('li', { hasText: 'Accepted change' });
    await expect(goals).toHaveCount(50);
    expect(await broken(next)).toEqual([]);
    if (browserName === 'chromium') {
      const path = info.outputPath(`turn-${named(look)}.png`);
      await page.screenshot({ path });
      if (SHOTS) {
        mkdirSync(SHOTS, { recursive: true });
        copyFileSync(path, join(SHOTS, `turn-${named(look)}.png`));
      }
    }
    await next.getByRole('button', { name: t.tasks.board.olderGoals(50, TOTAL) }).click();
    await expect(goals).toHaveCount(100);
    await expect(next.getByRole('button', { name: t.tasks.board.olderGoals(100, TOTAL) })).toBeVisible();
    expect(errors).toEqual([]);
  });
}
