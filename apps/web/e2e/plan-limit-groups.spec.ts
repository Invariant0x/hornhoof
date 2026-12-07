import { createHash } from 'node:crypto';
import { copyFileSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { nextSubscriptionResetAt, subscriptionFullness, subscriptionShare } from '@hornhoof/protocol/world';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { LANGUAGES, type ShippedLanguage } from '../src/i18n';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import { BUILTIN_SKINS, type BuiltinSkinId } from '../src/skins/registry';
import type { Limits, RunningAgent, SubView } from '../src/types';
import { createHornhoofLiveFixture } from '../src/world/live-sync';
import { SUB } from './agent-window-api';
import { ME, serveApi } from './api';

const SHOTS_DIR = process.env.HH_LIMIT_2351_SHOTS;
function saveShot(srcPath: string, name: string) {
  if (!SHOTS_DIR) return;
  mkdirSync(SHOTS_DIR, { recursive: true });
  copyFileSync(srcPath, join(SHOTS_DIR, name));
}

/* The card of a plan that keeps its limits by model group (#1589): Antigravity's Claude and GPT models used their week while
   its Gemini models have most of theirs, so the head of the card shows each window of each group under the group's name
   with what it used and when it resets (#2249), and the plan is ready. Made-up numbers; every answer of the server is the
   test's own. */

type Look = { lang: ShippedLanguage; skin: BuiltinSkinId; width: number; dir?: 'rtl' };
const lookName = ({ lang, skin, width, dir }: Look) => `${lang}, ${skin}, ${width}px${dir ? ', RTL' : ''}`;

const HOUR = 3_600_000;
/* The page's clock stands at this made-up moment and each reset is a fixed time from it, so the words of every reset, and
   where they wrap, are the same however long the page takes and in every engine. */
const NOW = Date.parse('2026-11-19T20:00:00.000Z');
function grouped(now: number): Limits {
  const at = (hours: number) => new Date(now + hours * HOUR).toISOString();
  const gemini = { name: 'Gemini Models', about: 'Models within this group: Gemini Flash, Gemini Pro', status: 'allowed' as const, windows: [{ name: 'five_hour', utilization: 0.1, resetsAt: at(3) }, { name: 'seven_day', utilization: 0.06, resetsAt: at(110) }], complete: true };
  const others = { name: 'Claude and GPT models', about: 'Models within this group: Claude Opus, Claude Sonnet, GPT-OSS', status: 'rejected' as const, windows: [{ name: 'five_hour', utilization: 1, resetsAt: at(4) }, { name: 'seven_day', utilization: 1, resetsAt: at(60) }], complete: true };
  return { status: 'rejected', windows: others.windows, complete: true, groups: [gemini, others] };
}

const agy = (now: number): SubView => ({
  ...SUB, id: 's-agy', provider: 'antigravity', label: 'Antigravity', owner: { id: 'p1', name: 'Ivan' }, agents: [], fallbacks: [], models: [],
  machines: [{ id: 'm1', hostname: 'example-node-01', status: 'ready', online: true }], limits: grouped(now), limitsUpdatedAt: new Date(now).toISOString(),
});

/* The machine the plan runs on, whose card says the plan's limit too. */
const MACHINE = { id: 'm1', hostname: 'example-node-01', os: 'linux', arch: 'x86_64', owner: { id: 'p1', name: 'Ivan' }, online: true, lastSeenAt: null,
  plans: [{ id: 's-agy', provider: 'antigravity', status: 'ready', online: true }], load: null, lendsTests: true, running: { agents: [], parts: [] }, programs: [], keepsBackups: false, heldBackups: 0 };

/* The same plan while its employees wait on one group (#2339): most of them run on the Claude and GPT models, whose five
   hours the provider switched off and says nothing of, and whose week is used, or refused with no window full. */
const employee = (id: string, model: string): RunningAgent => ({ id, canOpen: true, name: `Agent ${id}`, busy: false, title: null, department: null, provider: 'antigravity', model, since: null, task: null, withCeo: false });
function waiting(week: number) {
  return (now: number): SubView => {
    const plan = agy(now);
    const [gemini, others] = plan.limits!.groups!;
    const spent = { ...others!, windows: [{ name: 'five_hour', utilization: null, resetsAt: null }, { name: 'seven_day', utilization: week, resetsAt: new Date(now + 28 * HOUR).toISOString() }] };
    const agents = [employee('a1', 'claude-opus-5-5'), employee('a2', 'claude-sonnet-5-5'), employee('a3', 'gemini-4-argon')];
    return { ...plan, agents, limits: { ...plan.limits!, windows: spent.windows, groups: [gemini!, spent] } };
  };
}

async function opened(page: Page, look: Look, plan: (now: number) => SubView = agy, shown: readonly [string, string] = ['Gemini Models: 10%', 'Gemini Models: 6%']) {
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text()); });
  await page.setViewportSize({ width: look.width, height: 900 });
  await page.addInitScript(({ lang, skin, dir }) => {
    localStorage.setItem('hh-lang', lang);
    localStorage.setItem('hh-theme', skin);
    if (dir) document.addEventListener('DOMContentLoaded', () => { document.documentElement.dir = dir; });
  }, look);
  await page.clock.setFixedTime(NOW);
  await serveApi(page);
  await page.route('**/api/subscriptions', route => route.fulfill({ json: { subscriptions: [plan(NOW)] } }));
  await page.route('**/api/nodes/commands', route => route.fulfill({ json: { commands: [] } }));
  await page.route('**/api/machines', route => route.fulfill({ json: { machines: [MACHINE], builtin: null } }));
  await page.goto('/');
  const t = DICTIONARIES[look.lang];
  await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.subscriptions, exact: true }).click();
  const row = page.getByRole('row').filter({ has: page.getByRole('button', { name: t.tables.openCard('Antigravity') }) });
  const cell = row.locator('td').filter({ hasText: shown[0] });
  const weekCell = row.locator('td').filter({ hasText: shown[1] });
  await expect(cell).toBeVisible();
  await expect(weekCell).toBeVisible();
  await page.evaluate(async () => { await document.fonts.ready; });
  return { row, cell, weekCell, errors };
}

async function openCard(page: Page, look: Look, blocks = 4): Promise<Locator> {
  const t = DICTIONARIES[look.lang];
  await page.getByRole('button', { name: t.tables.openCard('Antigravity') }).click();
  const card = page.getByRole('article', { name: 'Antigravity, Ivan' });
  await expect(card.locator('.pl-limit')).toHaveCount(blocks);
  return card;
}

/* What breaks the limits as drawn: a piece out of the card, words cut or ended in dots, a page wider than its window. */
async function whole(view: Locator, selector: string): Promise<string[]> {
  return view.evaluate((root, selector) => {
    const out: string[] = [];
    const frame = root.getBoundingClientRect();
    const name = (el: Element) => `${el.tagName.toLowerCase()}.${el.className} "${(el.textContent ?? '').trim().slice(0, 40)}"`;
    const parts = [...root.querySelectorAll(selector)];
    for (const el of parts.flatMap(p => [p, ...p.querySelectorAll('*')])) {
      const r = el.getBoundingClientRect();
      if (r.width && (r.left < frame.left - 0.5 || r.right > frame.right + 0.5)) out.push(`${name(el)} stands out of the card`);
      const s = getComputedStyle(el);
      if (s.textOverflow === 'ellipsis') out.push(`${name(el)} ends its words in dots`);
      if (el.scrollWidth > el.clientWidth + 1 && s.overflowX !== 'visible') out.push(`${name(el)} is cut: ${el.scrollWidth} in ${el.clientWidth}`);
    }
    const words = document.createRange();
    for (const part of parts) {
      words.selectNodeContents(part);
      for (const r of words.getClientRects()) {
        if (r.width && (r.left < frame.left - 0.5 || r.right > frame.right + 0.5)) out.push(`${name(part)} has text outside its frame`);
      }
    }
    if (document.documentElement.scrollWidth > innerWidth) out.push(`the page is ${document.documentElement.scrollWidth}px wide in ${innerWidth}`);
    return out;
  }, selector);
}

/* A picture of the card in a window as tall as the page, so none of it scrolls away; the window is given back as it was. */
async function shoot(page: Page, piece: Locator, path: string): Promise<string> {
  const size = page.viewportSize()!;
  const tall = await page.evaluate(() => Math.max(innerHeight, ...[...document.querySelectorAll('*')].map(el => el.getBoundingClientRect().top + el.scrollHeight)));
  await page.setViewportSize({ width: size.width, height: Math.min(8000, Math.ceil(tall)) });
  await piece.screenshot({ path });
  await page.setViewportSize(size);
  return createHash('sha256').update(readFileSync(path)).digest('hex');
}

const LOOKS: Look[] = [
  ...LANGUAGES.flatMap(({ id: lang }) => BUILTIN_SKINS.flatMap(({ id: skin }) => [375, 1440].map(width => ({ lang, skin, width })))),
  ...[375, 1440].map(width => ({ lang: 'en' as const, skin: 'cyberpunk' as const, width, dir: 'rtl' as const })),
];

for (const look of LOOKS) {
  test(`shows the main model group in the list cell and every group on the card, in ${lookName(look)}`, async ({ page, browserName }, info) => {
    const t = DICTIONARIES[look.lang];
    const { cell, weekCell, errors } = await opened(page, look);
    const suffix = `${look.skin}-${look.dir ?? look.lang}-${look.width}.png`;
    if (browserName === 'chromium' && look.skin === 'cyberpunk') {
      const file = `cell-${suffix}`;
      const sha = await shoot(page, cell, info.outputPath(file));
      await info.attach(`${file} sha256`, { body: sha });
    }
    expect(await whole(cell, '.cell-lim')).toEqual([]);
    expect(await whole(weekCell, '.cell-lim')).toEqual([]);
    for (const [target, share] of [[cell, '10%'], [weekCell, '6%']] as const) {
      await expect(target).toContainText(t.subs.groupShare('Gemini Models', t.subs.usedAndReset(share, t.subs.resetsIn(''))).trim());
      await expect(target).not.toContainText('Claude and GPT models');
      await expect(target.getByRole('listitem')).toHaveCount(0);
      await expect(target.locator('.bar')).toHaveCount(1);
      await expect(target.locator('.bar.max')).toHaveCount(0);
      await expect(target.locator('.bar i')).toHaveAttribute('style', `width: ${share};`);
    }
    const bar = cell.locator('.bar');
    await expect(bar).toBeVisible();
    const [barBox, textBox] = await Promise.all([
      bar.boundingBox(),
      cell.locator('.cell-lim > span:last-child').boundingBox(),
    ]);
    const stacked = barBox!.y + barBox!.height <= textBox!.y + 1;
    const beside = look.dir === 'rtl' ? textBox!.x + textBox!.width <= barBox!.x + 1 : barBox!.x + barBox!.width <= textBox!.x + 1;
    expect(stacked || beside).toBe(true);
    if (stacked) expect(textBox!.y - (barBox!.y + barBox!.height)).toBeLessThanOrEqual(6);
    const card = await openCard(page, look);
    const windows = card.locator('.pl-limit');
    const names = ['Gemini Models', 'Claude and GPT models'].flatMap(group => [t.subs.groupShare(group, t.subs.hours(5)), t.subs.groupShare(group, t.subs.days(7))]);
    await expect(windows.locator('dt')).toHaveText(names);
    await expect(windows.locator('.pl-value')).toHaveText(['10%', '6%', '100%', '100%']);
    const [resets, reached] = [t.subs.resetsIn(''), t.subs.limitReached('x').replace('x', '')].map(words => words.trim().split(' ')[0]!);
    const lines = await windows.locator('.pl-reset').allTextContents();
    expect(lines.map(line => line.split(/\s/)[0])).toEqual([resets, resets, reached, reached]);
    /* The windows at their end alone are drawn at their end, with the bar of the list (#2345). */
    await expect(card.locator('.pl-limit.full')).toHaveCount(2);
    await expect(card.locator('.bar')).toHaveCount(4);
    await expect(card.locator('.bar.max')).toHaveCount(2);
    for (const [i, share] of ['10%', '6%', '100%', '100%'].entries()) {
      const track = windows.nth(i).locator('.bar');
      const fill = track.locator('i');
      await expect(fill).toHaveAttribute('style', `width: ${share};`);
      expect(await track.evaluate(el => getComputedStyle(el).backgroundColor)).not.toBe('rgba(0, 0, 0, 0)');
      const [trackBox, fillBox] = await Promise.all([track.boundingBox(), fill.boundingBox()]);
      expect(trackBox!.width).toBeGreaterThan(0);
      expect(trackBox!.height).toBeGreaterThan(0);
      /* It fills from the side its page is read from. */
      const edge = (box: { x: number; width: number }) => (look.dir === 'rtl' ? box.x + box.width : box.x);
      expect(Math.abs(edge(fillBox!) - edge(trackBox!))).toBeLessThanOrEqual(0.5);
      if (share === '100%') {
        expect(Math.abs(fillBox!.width - trackBox!.width)).toBeLessThanOrEqual(0.5);
        expect(Math.abs(fillBox!.height - trackBox!.height)).toBeLessThanOrEqual(0.5);
      }
    }
    /* The bars of one row stand on one line: all four at a desk's width, two by two on a phone. */
    const tops = await card.locator('.pl-limit .bar').evaluateAll(all => all.map(el => el.getBoundingClientRect().top));
    for (const row of look.width === 375 ? [[0, 1], [2, 3]] : [[0, 1, 2, 3]]) {
      expect(Math.max(...row.map(i => tops[i]!)) - Math.min(...row.map(i => tops[i]!))).toBeLessThanOrEqual(1);
    }
    /* A window's last line stands close under its bar, in a row or one under the other. */
    const gaps = await windows.evaluateAll(all => all.map(el => el.querySelector('.pl-reset')!.getBoundingClientRect().top - el.querySelector('.bar')!.getBoundingClientRect().bottom));
    expect(gaps.filter(gap => gap < 0 || gap > 6)).toEqual([]);
    /* One group at its limit leaves the plan ready: Gemini's turns go on. */
    await expect(card.locator('.cv-ident .status')).toHaveText(t.subs.states.ready);
    expect(await whole(card, '.pl')).toEqual([]);
    if (browserName === 'chromium' && look.skin === 'cyberpunk') {
      const file = `card-${suffix}`;
      const sha = await shoot(page, card, info.outputPath(file));
      await info.attach(`${file} sha256`, { body: sha });
    }
    expect(errors).toEqual([]);
  });
}

for (const look of LOOKS) {
  for (const [week, name] of [[1, 'its week used'], [0.4, 'no window full']] as const) {
    test(`shows the group its employees wait on in the list and on the card, ${name}, in ${lookName(look)}`, async ({ page }) => {
      const t = DICTIONARIES[look.lang];
      const group = 'Claude and GPT models';
      const held = t.cards.limitUntil(null);
      const share = `${group}: ${week * 100}%`;
      /* The provider told nothing of the five hours: with a full week their cell is empty, else it says the group is at
         its limit, as no window shows it. */
      const { row, weekCell, errors } = await opened(page, look, waiting(week), [share, share]);
      const five = weekCell.locator('xpath=preceding-sibling::td[1]');
      await expect(five).toHaveText(week === 1 ? '' : t.subs.groupShare(group, held));
      await expect(weekCell.locator('.bar.max')).toHaveCount(week === 1 ? 1 : 0);
      await expect(row).not.toContainText('Gemini Models');
      expect(await whole(five, '.cell-na')).toEqual([]);
      expect(await whole(weekCell, '.cell-lim')).toEqual([]);
      /* Under the group's name the head draws the one window told of, and where it is not full, the refusal in a block of
         its own. Gemini's two windows stand before them. */
      const card = await openCard(page, look, week === 1 ? 3 : 4);
      const blocks = card.locator('.pl-limit').filter({ has: page.locator('dt', { hasText: group }) });
      const window = t.subs.groupShare(group, t.subs.days(7));
      await expect(blocks.locator('dt')).toHaveText(week === 1 ? [window] : [window, group]);
      await expect(blocks.locator('.pl-value')).toHaveText([`${week * 100}%`]);
      await expect(blocks.and(card.locator('.full'))).toHaveCount(1);
      const refused = blocks.last().locator('.pl-reset > bdi');
      const [reached] = t.subs.limitReached('x').split('x');
      if (week === 1) await expect(refused).toContainText(reached!.trim());
      else await expect(refused).toHaveText(t.subs.limitReached(null));
      const reset = blocks.first().locator('.pl-reset > bdi');
      await expect(reset).toHaveAttribute('title', /\d/);
      const [onCard, exact] = [(await reset.textContent())!, (await reset.getAttribute('title'))!];
      await expect(card).not.toContainText(t.subs.resetUnknown);
      await expect(card).not.toContainText('\u2013');
      expect(await whole(card, '.pl')).toEqual([]);
      /* Its machine says the same: until the reset in its one form, with the same time, the exact one in the tooltip. */
      await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.machines, exact: true }).click();
      await page.getByRole('button', { name: t.tables.openCard(MACHINE.hostname), exact: true }).click();
      const machine = page.getByRole('article', { name: MACHINE.hostname });
      await machine.getByRole('tab', { name: new RegExp(`^${t.cards.tabs.plans}`) }).click();
      const said = machine.locator('.pl-line > span > span');
      const until = week === 1 ? t.subs.usedAndReset(held, t.subs.resetsIn('')).trim() : held;
      await expect(said).toContainText(t.subs.groupShare(group, until));
      if (week === 1) {
        await expect(said).toHaveAttribute('title', exact);
        expect((await said.textContent())!.match(/\d+/g)).toEqual(onCard.match(/\d+/g));
      } else await expect(said).not.toHaveAttribute('title', /./);
      expect(await whole(machine, '.pl-line')).toEqual([]);
      expect(errors).toEqual([]);
    });
  }
}

/* The colour a token of the page's skin paints. */
const painted = (page: Page, tokens: string[]) => page.evaluate(tokens => tokens.map(token => {
  const probe = document.body.appendChild(document.createElement('span'));
  probe.style.color = `var(${token})`;
  const color = getComputedStyle(probe).color;
  probe.remove();
  return color;
}), tokens);

const FULL_WEEK = ['Claude and GPT models: 100%', 'Claude and GPT models: 100%'] as const;

for (const look of LOOKS.filter(look => !look.dir)) {
  test(`draws a limit at its end one way in the list, on the card and on its machine, in ${lookName(look)}`, async ({ page }, info) => {
    const t = DICTIONARIES[look.lang];
    const { row, weekCell, errors } = await opened(page, look, waiting(1), FULL_WEEK);
    const [ink, pink, pinkInk] = await painted(page, ['--ink', '--pink', '--pink-ink']);
    const words = weekCell.locator('.limit-held');
    expect(await row.locator('.limit-held').count()).toBe(1);
    await expect(weekCell.locator('.bar.max i')).toHaveCSS('background-color', pink!);
    await expect(words).toHaveCSS('color', pinkInk!);
    await expect(words.locator('bdi')).toHaveCSS('color', pinkInk!);
    expect(await whole(row, 'td')).toEqual([]);
    if (SHOTS_DIR) {
      const rowFile = `row-100-${look.skin}-${look.lang}-${look.width}.png`;
      await shoot(page, row, info.outputPath(rowFile));
      saveShot(info.outputPath(rowFile), rowFile);
    }
    const said = (await words.textContent())!;
    /* The head of the card: the list's pink bar, the share in the ink of words, that it is reached in pink ink. */
    const card = await openCard(page, look, 3);
    const spent = card.locator('.pl-limit.full');
    await expect(spent.locator('.bar.max i')).toHaveCSS('background-color', pink!);
    await expect(spent.locator('.pl-value')).toHaveCSS('color', ink!);
    await expect(spent.locator('.pl-reset')).toHaveCSS('color', pinkInk!);
    expect((await spent.locator('.pl-reset').textContent())!.toLowerCase()).toBe(said.toLowerCase());
    await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.machines, exact: true }).click();
    await page.getByRole('button', { name: t.tables.openCard(MACHINE.hostname), exact: true }).click();
    const machine = page.getByRole('article', { name: MACHINE.hostname });
    await machine.getByRole('tab', { name: new RegExp(`^${t.cards.tabs.plans}`) }).click();
    await expect(machine.locator('.pl-line > span')).toHaveCSS('color', pinkInk!);
    expect(errors).toEqual([]);
  });
}

/* The waiting plan refused on its week after an earlier fuller five-hour window already started over (#2351). */
const expiredFullest = (now: number): SubView => {
  const plan = waiting(0.4)(now);
  const [gemini, others] = plan.limits!.groups!;
  const windows = [
    { name: 'five_hour', utilization: 0.85, resetsAt: new Date(now - 60_000).toISOString() },
    others!.windows[1]!,
  ];
  return {
    ...plan,
    limitsUpdatedAt: new Date(now - 120_000).toISOString(),
    limits: { ...plan.limits!, windows, groups: [gemini!, { ...others!, windows }] },
  };
};

async function openMapSupply(page: Page, lang: ShippedLanguage, width: number, makePlan: (now: number) => SubView) {
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text()); });
  await page.setViewportSize({ width, height: 900 });
  await page.addInitScript(chosenLang => {
    localStorage.setItem('hh-lang', chosenLang);
    localStorage.setItem('hh-theme', 'egypt');
  }, lang);
  await page.clock.setFixedTime(NOW);
  const raw = makePlan(NOW);
  const sub = { ...raw, limitsUpdatedAt: raw.limitsUpdatedAt ?? null };
  const full = subscriptionFullness(sub, NOW);
  const baseWorld = createHornhoofLiveFixture();
  const worldState = {
    ...baseWorld,
    subscriptions: baseWorld.subscriptions.map((entry, idx) =>
      idx === 0
        ? {
            ...entry,
            label: sub.label,
            provider: sub.provider,
            kind: sub.kind,
            status: sub.status,
            fullness: full.fullness,
            exhausted: full.exhausted,
            active: full.active,
            resetsAt: nextSubscriptionResetAt(sub, NOW),
            share: subscriptionShare(sub, NOW),
          }
        : entry,
    ),
  };
  await serveApi(page);
  await page.route('**/api/me', route => route.fulfill({ json: { ...ME, company: { ...ME.company, theme: 'egypt' } } }));
  await page.route('**/api/world/state', route => route.fulfill({ json: worldState }));
  await page.goto('/');
  await expect(page.locator('[data-world-canvas="egypt"]')).toBeVisible();
  await page.waitForFunction(() => {
    const h = (window as unknown as { __WORLD_PRODUCT__?: { getBuildings: () => unknown[] } }).__WORLD_PRODUCT__;
    return Boolean(h && h.getBuildings().length > 0);
  });
  await page.evaluate(() => {
    const h = (window as unknown as { __WORLD_PRODUCT__: { flushVisibleBakes: () => void; selectBuildingByKind: (kind: string, index?: number) => unknown } }).__WORLD_PRODUCT__;
    h.flushVisibleBakes();
    h.selectBuildingByKind('supply', 0);
  });
  const card = page.getByTestId('world-side-card');
  await expect(card).toHaveAttribute('data-card-kind', 'subscription');
  await page.evaluate(async () => { await document.fonts.ready; });
  return { card, errors };
}

for (const lang of LANGUAGES.map(l => l.id)) {
  for (const width of [375, 1440] as const) {
    test(`shows 100% refusal words in pink ink and drives the map card bar from the refusal window in ${lang}, ${width}px (#2351)`, async ({ page }, info) => {
      const t = DICTIONARIES[lang];
      const [reached] = t.subs.limitReached('x').split('x');

      const fullRun = await openMapSupply(page, lang, width, waiting(1));
      const [pink, pinkInk] = await painted(page, ['--pink', '--pink-ink']);
      await expect(page.getByTestId('world-sub-remaining')).toContainText('100%');
      await expect(page.getByTestId('world-sub-bar')).toHaveClass(/max/);
      await expect(page.getByTestId('world-sub-bar').locator('i')).toHaveAttribute('style', 'width: 100%;');
      await expect(page.getByTestId('world-sub-bar').locator('i')).toHaveCSS('background-color', pink!);
      const fullHeld = fullRun.card.locator('p.limit-held');
      expect(await fullHeld.count()).toBe(1);
      await expect(fullHeld).toContainText(reached!.trim());
      await expect(fullHeld).toHaveCSS('color', pinkInk!);
      expect(await whole(fullRun.card, '.world-card-section')).toEqual([]);
      if (SHOTS_DIR) {
        const file100 = `map-card-100-egypt-${lang}-${width}.png`;
        await shoot(page, fullRun.card, info.outputPath(file100));
        saveShot(info.outputPath(file100), file100);
      }
      expect(fullRun.errors).toEqual([]);

      const refRun = await openMapSupply(page, lang, width, expiredFullest);
      await expect(page.getByTestId('world-sub-remaining')).toContainText('40%');
      await expect(page.getByTestId('world-sub-remaining')).not.toContainText('85%');
      await expect(page.getByTestId('world-sub-bar')).toHaveClass(/max/);
      await expect(page.getByTestId('world-sub-bar').locator('i')).toHaveAttribute('style', 'width: 40%;');
      await expect(page.getByTestId('world-sub-bar').locator('i')).toHaveCSS('background-color', pink!);
      const refHeld = refRun.card.locator('p.limit-held');
      await expect(refHeld).toContainText(reached!.trim());
      await expect(refHeld).toHaveCSS('color', pinkInk!);
      const resetDigits = (await page.getByTestId('world-sub-reset').textContent())!.match(/\d+/g);
      expect((await refHeld.textContent())!.match(/\d+/g)).toEqual(resetDigits);
      expect(await whole(refRun.card, '.world-card-section')).toEqual([]);
      if (SHOTS_DIR) {
        const fileRef = `map-card-refusal-window-egypt-${lang}-${width}.png`;
        await shoot(page, refRun.card, info.outputPath(fileRef));
        saveShot(info.outputPath(fileRef), fileRef);
      }
      expect(refRun.errors).toEqual([]);
    });
  }
}

/* The waiting plan refused with room in both of its windows (#2347). */
const roomy = (now: number): SubView => {
  const plan = waiting(0.75)(now);
  const [gemini, others] = plan.limits!.groups!;
  const five = { name: 'five_hour', utilization: 0.4, resetsAt: new Date(now + 4 * HOUR).toISOString() };
  const spent = { ...others!, windows: [five, others!.windows[1]!] };
  return { ...plan, limits: { ...plan.limits!, windows: spent.windows, groups: [gemini!, spent] } };
};

for (const look of LOOKS.filter(look => !look.dir)) {
  test(`shows a refusal with room in every window one way in the list and on the card, in ${lookName(look)}`, async ({ page }) => {
    const { row, weekCell, errors } = await opened(page, look, roomy, ['Claude and GPT models: 40%', 'Claude and GPT models: 75%']);
    const [pink, pinkInk] = await painted(page, ['--pink', '--pink-ink']);
    const words = weekCell.locator('.limit-held');
    expect(await row.locator('.limit-held').count()).toBe(1);
    await expect(weekCell.locator('.bar.max i')).toHaveCSS('background-color', pink!);
    await expect(words).toHaveCSS('color', pinkInk!);
    await expect(words.locator('bdi')).toHaveCSS('color', pinkInk!);
    expect(await whole(row, 'td')).toEqual([]);
    const said = (await words.textContent())!;
    const card = await openCard(page, look);
    const spent = card.locator('.pl-limit.full');
    await expect(spent).toHaveCount(1);
    await expect(spent.locator('.bar.max i')).toHaveCSS('background-color', pink!);
    await expect(spent.locator('.pl-reset')).toHaveCSS('color', pinkInk!);
    /* The same words and reset, which start a sentence of their own on the card. */
    expect((await spent.locator('.pl-reset').textContent())!.toLowerCase()).toBe(said.toLowerCase());
    expect(errors).toEqual([]);
  });
}

/* The waiting plan refused on its Opus week, which the list has no column for, with room in its five hours and week. */
const offList = (now: number): SubView => {
  const plan = waiting(0.5)(now);
  const [gemini, others] = plan.limits!.groups!;
  const at = (hours: number) => new Date(now + hours * HOUR).toISOString();
  const windows = [
    { name: 'five_hour', utilization: 0.4, resetsAt: at(4) },
    { name: 'seven_day', utilization: 0.5, resetsAt: at(4) },
    { name: 'seven_day_opus', utilization: 0.8, resetsAt: at(28) },
  ];
  return { ...plan, limits: { ...plan.limits!, windows, groups: [gemini!, { ...others!, windows }] } };
};

for (const look of LOOKS.filter(look => look.skin === 'cyberpunk')) {
  test(`says a refusal on a window with no column on a line of its own under the week's words, in ${lookName(look)}`, async ({ page }) => {
    const { weekCell, errors } = await opened(page, look, offList, ['Claude and GPT models: 40%', 'Claude and GPT models: 50%']);
    const words = weekCell.locator('.cell-lim > span:not(.bar):not(.limit-held)');
    const held = weekCell.locator('.cell-lim > .limit-held');
    await expect(held).toHaveCount(1);
    const [w, h] = [(await words.boundingBox())!, (await held.boundingBox())!];
    /* It starts where the week's words start, in their column and not in the bar's, whichever way the page reads. */
    const start = (box: { x: number; width: number }) => (look.dir === 'rtl' ? box.x + box.width : box.x);
    expect(Math.abs(start(h) - start(w))).toBeLessThanOrEqual(0.5);
    expect(h.y).toBeGreaterThanOrEqual(w.y + w.height - 0.5);
    expect(await whole(weekCell, '.cell-lim')).toEqual([]);
    expect(errors).toEqual([]);
  });
}

/* The waiting plan with a role for its second employee alone. */
const oneRole = (now: number): SubView => {
  const plan = waiting(1)(now);
  return { ...plan, agents: plan.agents!.map((agent, i) => (i === 1 ? { ...agent, title: { en: 'Backend engineer', ru: 'Бэкенд-разработчик' } } : agent)) };
};

for (const look of LOOKS.filter(look => look.skin === 'cyberpunk' && !look.dir)) {
  test(`keeps no line for a role an employee has not between its name and its model, in ${lookName(look)}`, async ({ page }) => {
    await opened(page, look, oneRole, FULL_WEEK);
    const card = await openCard(page, look, 3);
    const tiles = card.locator('.emp-tile');
    await expect(tiles).toHaveCount(3);
    /* How far each tile's model stands under its name. */
    const gaps = await tiles.evaluateAll(all => all.map(tile => tile.querySelector('.emp-r3')!.getBoundingClientRect().top - tile.querySelector('.emp-r1')!.getBoundingClientRect().bottom));
    expect(gaps[0]).toBeLessThanOrEqual(4);
    expect(gaps[2]).toBeLessThanOrEqual(4);
    /* The role there is stands between them. */
    await expect(tiles.nth(1).locator('.emp-r2')).toBeVisible();
    expect(gaps[1]).toBeGreaterThanOrEqual(18);
  });
}

/* The list as entries, on a phone and, where its table needs more than its frame, wider than one; and as a table on a
   desk. */
const LIST_LOOKS: Look[] = LANGUAGES.flatMap(({ id: lang }) => [375, 820, 1440].map(width => ({ lang, skin: 'cyberpunk' as const, width })));

for (const look of LIST_LOOKS) {
  test(`names no window and no tokens without a value in the list, in ${lookName(look)}`, async ({ page }) => {
    const t = DICTIONARIES[look.lang];
    /* Its five hours nobody told of, and no tokens, as from an older server. */
    const { row } = await opened(page, look, waiting(1), FULL_WEEK);
    const entries = await page.locator('.dt > thead').isHidden();
    expect(entries).toBe(look.width < 1440);
    const named = await row.locator('td[data-label]:visible').evaluateAll(all => all.map(td => td.getAttribute('data-label')!.replace(/[\u2066\u2069]/g, '')));
    const [first, week, last] = [[t.tables.owner, t.tables.serves, t.subs.columns.machine], t.subs.days(7), t.tables.agents];
    const valued = [...first, week, last];
    /* A table keeps the empty cells, each under its column. */
    const all = [...first, t.subs.hours(5), week, t.subs.tokensColumn, last];
    expect(named).toEqual(entries ? valued : all);
  });
}

/* Each number of the card with the unit or word it goes with, as "14 h", "1 online" or "Input 0", that lands on two lines:
   a pair whose pieces of text do not share one line box (#1601). */
async function splitPairs(card: Locator): Promise<string[]> {
  return card.evaluate(root => {
    const out: string[] = [];
    const oneLine = (range: Range) => {
      const tops = [...range.getClientRects()].filter(r => r.width > 0).map(r => r.top + r.height / 2);
      return Math.max(...tops) - Math.min(...tops) < 2;
    };
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      for (const pair of (node.textContent ?? '').matchAll(/\d+[  ]\p{L}+|\p{L}+:[  ]\d+/gu)) {
        const range = document.createRange();
        range.setStart(node, pair.index);
        range.setEnd(node, pair.index + pair[0].length);
        if (!oneLine(range)) out.push(pair[0]);
      }
    }
    return out;
  });
}

for (const look of LOOKS.filter(look => look.width === 375)) {
  test(`keeps each number of the card on one line with its unit, and still wraps between them, in ${lookName(look)}`, async ({ page }) => {
    const { errors } = await opened(page, look);
    const card = await openCard(page, look);
    expect(await splitPairs(card)).toEqual([]);
    /* A reset longer than its column wraps between its pieces, "4 days" over "14 h", and nothing of the card is cut for it. */
    expect(await whole(card, '.pl')).toEqual([]);
    expect(errors).toEqual([]);
  });
}
