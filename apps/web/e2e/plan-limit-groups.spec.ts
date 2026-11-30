import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { LANGUAGES, type ShippedLanguage } from '../src/i18n';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import { BUILTIN_SKINS, type BuiltinSkinId } from '../src/skins/registry';
import type { Limits, SubView } from '../src/types';
import { SUB } from './agent-window-api';
import { serveApi } from './api';

/* The card of a plan that keeps its limits by model group (#1589): Antigravity's Claude and GPT models used their week while
   its Gemini models have most of theirs, so the head of the card shows each window of each group under the group's name
   with what it used and when it resets (#2249), and the plan is ready. Made-up numbers; every answer of the server is the
   test's own. */

type Look = { lang: ShippedLanguage; skin: BuiltinSkinId; width: number; dir?: 'rtl' };
const lookName = ({ lang, skin, width, dir }: Look) => `${lang}, ${skin}, ${width}px${dir ? ', RTL' : ''}`;

const HOUR = 3_600_000;
/* Resets a fixed time from the moment the page opens, so the words of each reset read the same in every engine. */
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

async function opened(page: Page, look: Look) {
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text()); });
  await page.setViewportSize({ width: look.width, height: 900 });
  await page.addInitScript(({ lang, skin, dir }) => {
    localStorage.setItem('hh-lang', lang);
    localStorage.setItem('hh-theme', skin);
    if (dir) document.addEventListener('DOMContentLoaded', () => { document.documentElement.dir = dir; });
  }, look);
  await serveApi(page);
  await page.route('**/api/subscriptions', route => route.fulfill({ json: { subscriptions: [agy(Date.now())] } }));
  await page.route('**/api/nodes/commands', route => route.fulfill({ json: { commands: [] } }));
  await page.goto('/');
  const t = DICTIONARIES[look.lang];
  await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.subscriptions, exact: true }).click();
  const row = page.getByRole('row').filter({ has: page.getByRole('button', { name: t.tables.openCard('Antigravity') }) });
  const cell = row.locator('td').filter({ hasText: 'Gemini Models: 10%' });
  const weekCell = row.locator('td').filter({ hasText: 'Gemini Models: 6%' });
  await expect(cell).toBeVisible();
  await expect(weekCell).toBeVisible();
  await page.evaluate(async () => { await document.fonts.ready; });
  return { cell, weekCell, errors };
}

async function openCard(page: Page, look: Look): Promise<Locator> {
  const t = DICTIONARIES[look.lang];
  await page.getByRole('button', { name: t.tables.openCard('Antigravity') }).click();
  const card = page.getByRole('article', { name: 'Antigravity, Ivan' });
  await expect(card.locator('.pl-limit')).toHaveCount(4);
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
    /* The windows at their end alone are drawn in the warning colour. */
    await expect(card.locator('.pl-limit.full')).toHaveCount(2);
    await expect(card.locator('.cb-bar')).toHaveCount(4);
    await expect(card.locator('.cb-bar.warn')).toHaveCount(2);
    for (const [i, share] of ['10%', '6%', '100%', '100%'].entries()) {
      const track = windows.nth(i).locator('.cb-bar');
      const fill = track.locator('i');
      await expect(fill).toHaveAttribute('style', `inline-size: ${share};`);
      expect(await track.evaluate(el => getComputedStyle(el).backgroundColor)).not.toBe('rgba(0, 0, 0, 0)');
      const [trackBox, fillBox] = await Promise.all([track.boundingBox(), fill.boundingBox()]);
      expect(trackBox!.width).toBeGreaterThan(0);
      expect(trackBox!.height).toBeGreaterThan(0);
      if (share === '100%') {
        expect(Math.abs(fillBox!.width - trackBox!.width)).toBeLessThanOrEqual(0.5);
        expect(Math.abs(fillBox!.height - trackBox!.height)).toBeLessThanOrEqual(0.5);
      }
    }
    /* The bars of one row stand on one line: all four at a desk's width, two by two on a phone. */
    const tops = await card.locator('.cb-bar').evaluateAll(all => all.map(el => el.getBoundingClientRect().top));
    for (const row of look.width === 375 ? [[0, 1], [2, 3]] : [[0, 1, 2, 3]]) {
      expect(Math.max(...row.map(i => tops[i]!)) - Math.min(...row.map(i => tops[i]!))).toBeLessThanOrEqual(1);
    }
    /* A window's last line stands close under its bar, in a row or one under the other. */
    const gaps = await windows.evaluateAll(all => all.map(el => el.querySelector('.pl-reset')!.getBoundingClientRect().top - el.querySelector('.cb-bar')!.getBoundingClientRect().bottom));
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
