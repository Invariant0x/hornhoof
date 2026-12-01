import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { LANGUAGES, type ShippedLanguage } from '../src/i18n';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import { BUILTIN_SKINS, type BuiltinSkinId } from '../src/skins/registry';
import type { Limits, RunningAgent, SubView } from '../src/types';
import { SUB } from './agent-window-api';
import { serveApi } from './api';

/* The card of a plan that keeps its limits by model group (#1589): Antigravity's Claude and GPT models used their week while
   its Gemini models have most of theirs, so the card shows each group under its own name with what it used and when it
   resets, and the plan is ready. Made-up numbers; every answer of the server is the test's own. */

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

async function openCard(page: Page, look: Look): Promise<Locator> {
  const t = DICTIONARIES[look.lang];
  await page.getByRole('button', { name: t.tables.openCard('Antigravity') }).click();
  const card = page.getByRole('article', { name: 'Antigravity, Ivan' });
  await expect(card.getByRole('heading', { name: t.subs.groupLimits('Gemini Models') })).toBeVisible();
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
    await expect(card.getByRole('heading', { name: t.subs.limits, exact: true })).toHaveCount(0);
    for (const [group, shares, maxBars] of [['Gemini Models', ['10%', '6%'], 0], ['Claude and GPT models', ['100%', '100%'], 2]] as const) {
      const part = card.locator('.part').filter({ has: page.getByRole('heading', { name: t.subs.groupLimits(group) }) });
      await expect(part.locator('.gauge .g-l')).toHaveText([t.subs.hours(5), t.subs.days(7)]);
      await expect(part.locator('.gauge .g-f b')).toHaveText([...shares]);
      for (const reset of await part.locator('.gauge .g-s').allTextContents()) expect(reset).toMatch(look.lang === 'en' ? /^resets in / : /^до сброса /);
      await expect(part.locator('.bar')).toHaveCount(2);
      await expect(part.locator('.bar.max')).toHaveCount(maxBars);
      for (let i = 0; i < shares.length; i++) {
        const track = part.locator('.bar').nth(i);
        const fill = track.locator('i');
        await expect(fill).toHaveAttribute('style', `width: ${shares[i]};`);
        expect(await track.evaluate(el => getComputedStyle(el).backgroundColor)).not.toBe('rgba(0, 0, 0, 0)');
        const [trackBox, fillBox] = await Promise.all([track.boundingBox(), fill.boundingBox()]);
        expect(trackBox!.width).toBeGreaterThan(0);
        expect(trackBox!.height).toBeGreaterThan(0);
        if (shares[i] === '100%') {
          expect(Math.abs(fillBox!.width - trackBox!.width)).toBeLessThanOrEqual(0.5);
          expect(Math.abs(fillBox!.height - trackBox!.height)).toBeLessThanOrEqual(0.5);
        }
      }
    }
    const geminiPart = card.locator('.part').filter({ has: page.getByRole('heading', { name: t.subs.groupLimits('Gemini Models') }) });
    const othersPart = card.locator('.part').filter({ has: page.getByRole('heading', { name: t.subs.groupLimits('Claude and GPT models') }) });
    const [geminiRow, othersRow, geminiFive, othersFive] = await Promise.all([
      geminiPart.locator('.gauges').boundingBox(),
      othersPart.locator('.gauges').boundingBox(),
      geminiPart.locator('.gauge').first().boundingBox(),
      othersPart.locator('.gauge').first().boundingBox(),
    ]);
    expect(Math.abs(othersRow!.height - geminiRow!.height)).toBeLessThanOrEqual(0.5);
    expect(Math.abs(othersFive!.height - geminiFive!.height)).toBeLessThanOrEqual(0.5);
    /* One group at its limit leaves the plan ready: Gemini's turns go on. */
    await expect(card.locator('.status')).toHaveText(t.subs.states.ready);
    expect(await whole(card, '.part:has(.gauges)')).toEqual([]);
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
      const card = await openCard(page, look);
      const part = card.locator('.part').filter({ has: page.getByRole('heading', { name: t.subs.groupLimits(group) }) });
      await expect(part.locator('.gauge .g-l')).toHaveText([t.subs.days(7)]);
      await expect(part.locator('.gauge .g-f b')).toHaveText([`${week * 100}%`]);
      await expect(part.locator('.part-note')).toHaveCount(week === 1 ? 0 : 1);
      /* The card and its machine say the same words: until the reset in its one form, the exact time in their tooltip. */
      const said = card.locator('.stline > span:last-child > span, .plist small > span');
      const until = week === 1 ? t.subs.usedAndReset(held, t.subs.resetsIn('')).trim() : held;
      await expect(said).toHaveCount(2);
      for (const line of await said.all()) {
        await expect(line).toContainText(t.subs.groupShare(group, until));
        if (week === 1) await expect(line).toHaveAttribute('title', /\d/);
        else await expect(line).not.toHaveAttribute('title', /./);
      }
      await expect(card).not.toContainText(t.subs.resetUnknown);
      await expect(card).not.toContainText('\u2013');
      expect(await whole(card, '.part')).toEqual([]);
      expect(errors).toEqual([]);
    });
  }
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
    for (const label of root.querySelectorAll('.gauge .g-s > span')) {
      const range = document.createRange();
      range.selectNodeContents(label);
      if (!oneLine(range)) out.push(label.textContent ?? '');
    }
    return out;
  });
}

for (const look of LOOKS.filter(look => look.width === 375)) {
  test(`keeps each number of the card on one line with its unit, and still wraps between them, in ${lookName(look)}`, async ({ page }) => {
    const { errors } = await opened(page, look);
    const card = await openCard(page, look);
    expect(await splitPairs(card)).toEqual([]);
    /* A reset longer than its tile wraps between its pieces, "4 days" over "14 h", and nothing of the card is cut for it. */
    expect(await whole(card, '.part:has(.gauges)')).toEqual([]);
    expect(errors).toEqual([]);
  });
}
