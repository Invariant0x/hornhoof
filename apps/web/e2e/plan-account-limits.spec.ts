import { copyFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { UNKNOWN_WINDOW } from '@hornhoof/protocol';
import { expect, test, type Locator, type Page } from '@playwright/test';
import type { ShippedLanguage } from '../src/i18n';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import type { BuiltinSkinId } from '../src/skins/registry';
import type { Limits, PlanQuota, SubView } from '../src/types';
import { SUB } from './agent-window-api';
import { serveApi } from './api';

/* #2149: the card of a Codex plan whose quota counts by account. Its Machines tab shows each account with its machines: one
   shared by two machines that is at its limit and waits for a check of Hornhoof's, as its provider said no time; one its
   provider did not confirm, whose machine is offline, with its last reading and its time; one whose reset passed with no
   reading since; and one never read. A plan whose every account is at its limit says in its head when it checks again.
   Made-up machines, numbers and times; every answer of the server is the test's own. Chromium leaves its pictures in
   HH_2149_SHOTS where that is set. */
const SHOTS = process.env.HH_2149_SHOTS;
const MINUTE = 60_000;
const NOW = Date.parse('2026-11-19T20:00:00.000Z');
const at = (minutes: number) => new Date(NOW + minutes * MINUTE).toISOString();
const fiveHours = (utilization: number, resetsAt: string | null = at(180)) => ({ name: 'five_hour', utilization, resetsAt });
const PROBED: Limits = { status: 'rejected', windows: [fiveHours(0.5), { name: UNKNOWN_WINDOW, utilization: 1, resetsAt: null }], probeAt: at(12) };
const ROOM: Limits = { status: 'allowed', windows: [fiveHours(0.2)] };
const quota = (machineIds: string[], limits: Limits | null, minutesAgo: number | null, confirmed = true): PlanQuota =>
  ({ machineIds, confirmed, limits, limitsUpdatedAt: minutesAgo === null ? null : at(-minutesAgo) });
const machine = (id: string, online: boolean) => ({ id, hostname: `${id}-box`, status: 'ready' as const, online });

const MIXED: PlanQuota[] = [
  quota(['alpha', 'beta'], PROBED, 1),
  quota(['gamma'], ROOM, 5, false),
  quota(['delta'], { status: 'rejected', windows: [fiveHours(1, at(-10))] }, 180),
  quota(['omega'], null, null),
];
const ALL_HELD: PlanQuota[] = [quota(['alpha', 'beta'], PROBED, 1), quota(['delta'], { status: 'rejected', windows: [fiveHours(1, at(120))] }, 2)];

const codex = (limits: Limits, quotas: PlanQuota[]): SubView => ({
  ...SUB, id: 's-codex', label: 'Codex', agents: [], fallbacks: [], models: [],
  machines: [machine('alpha', true), machine('beta', true), machine('gamma', false), machine('delta', true), machine('omega', true)],
  limits, limitsUpdatedAt: at(-1), quotas,
});

type Look = { lang: ShippedLanguage; skin: BuiltinSkinId; width: number };
const LOOKS: Look[] = (['en', 'ru'] as const).flatMap(lang => (['light', 'cyberpunk'] as const).flatMap(skin => [375, 1440].map(width => ({ lang, skin, width }))));

async function opened(page: Page, look: Look, plan: SubView): Promise<{ card: Locator; errors: string[] }> {
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text()); });
  await page.setViewportSize({ width: look.width, height: 900 });
  await page.addInitScript(({ lang, skin }) => { localStorage.setItem('hh-lang', lang); localStorage.setItem('hh-theme', skin); }, look);
  await page.clock.setFixedTime(NOW);
  await serveApi(page);
  await page.route('**/api/subscriptions', route => route.fulfill({ json: { subscriptions: [plan] } }));
  await page.route('**/api/nodes/commands', route => route.fulfill({ json: { commands: [] } }));
  await page.goto('/');
  const t = DICTIONARIES[look.lang];
  await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.subscriptions, exact: true }).click();
  await page.getByRole('button', { name: t.tables.openCard('Codex') }).click();
  const card = page.getByRole('article', { name: 'Codex, Ivan' });
  await expect(card).toBeVisible();
  await page.evaluate(async () => { await document.fonts.ready; });
  return { card, errors };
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

async function shoot(piece: Locator, name: string, path: string): Promise<void> {
  await piece.screenshot({ path });
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  copyFileSync(path, join(SHOTS, name));
}

const named = ({ lang, skin, width }: Look) => `${lang}-${skin}-${width}`;

for (const look of LOOKS) {
  test(`shows the quota of each account on the Machines tab, in ${named(look)}`, async ({ page, browserName }, info) => {
    const t = DICTIONARIES[look.lang];
    const { card, errors } = await opened(page, look, codex(ROOM, MIXED));
    await card.getByRole('tab', { name: t.cards.tabs.machines }).click();
    const block = card.locator('section.cb-block').filter({ has: page.getByRole('heading', { name: t.subs.quotas.title }) });
    await expect(block).toBeVisible();
    const line = (hosts: string) => block.locator('dt').filter({ hasText: hosts }).locator('xpath=following-sibling::dd[1]');
    await expect(line('alpha-box, beta-box')).toContainText(t.subs.probeIn('').trim());
    await expect(line('alpha-box, beta-box')).not.toContainText(t.subs.resetsIn('').trim());
    await expect(line('gamma-box')).toContainText(t.subs.quotas.offline('').trim());
    await expect(line('gamma-box')).toContainText(t.subs.quotas.unconfirmed);
    await expect(line('delta-box')).not.toContainText(t.cards.limitUntil(null));
    await expect(line('omega-box')).toHaveText(t.subs.quotas.unknown);
    expect(await broken(block)).toEqual([]);
    if (browserName === 'chromium') await shoot(block, `quotas-${named(look)}.png`, info.outputPath(`quotas-${named(look)}.png`));
    expect(errors).toEqual([]);
  });

  test(`says in the head when a plan whose every account is at its limit checks again, in ${named(look)}`, async ({ page, browserName }, info) => {
    const t = DICTIONARIES[look.lang];
    const { card, errors } = await opened(page, look, codex(PROBED, ALL_HELD));
    const unknown = card.locator('.pl-limit').filter({ hasText: t.subs.unknownWindow });
    /* The words before the time of the next check: cut at a mark no language's words hold, as an x of the English "next" was. */
    const probe = t.subs.limitProbe('@'), before = probe.slice(0, probe.indexOf('@')).trim();
    expect(before).not.toBe('');
    await expect(unknown.locator('.pl-reset')).toContainText(before);
    /* Five hours for the window its provider named, and no length for the one it did not. */
    await expect(card.locator('.pl-limit dt')).toHaveText([new RegExp(`^5\\s${t.subs.hours(5).split(' ')[1]}$`), t.subs.unknownWindow]);
    expect(await broken(card.locator('.pl'))).toEqual([]);
    if (browserName === 'chromium') await shoot(card.locator('.pl'), `head-${named(look)}.png`, info.outputPath(`head-${named(look)}.png`));
    expect(errors).toEqual([]);
  });
}
