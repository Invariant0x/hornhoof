import { writeFileSync } from 'node:fs';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { en } from '../src/i18n/en';
import { ru } from '../src/i18n/ru';
import type { Messages } from '../src/i18n';
import type { SubView } from '../src/types';
import { SUB } from './agent-window-api';
import { box, serveApi } from './api';
import { focusRing, offences, sizes } from './owner-screens-look';
import type { Measured } from './owner-screens-sizes';

/* The Settings tab of a working plan's card on Subscriptions & API (#2249), by Design's variant A of #2223: the Account
   block with Run a test, the one filled button, and Remove in its title, the fallback plans numbered in a block of their
   own with Add in its title and each model's whole value shown, and the Tasks block. Every answer of the server is the
   test's own. Run in Chromium, Firefox and WebKit by plan-card-lower.config.ts, which compares the sizes each test leaves
   between the engines. */

type Lang = 'en' | 'ru';
type Theme = 'light' | 'dark';
type Look = { lang: Lang; theme: Theme; width: number; dir: 'ltr' | 'rtl' };
const MESSAGES: Record<Lang, Messages> = { en, ru };
/* Dark is the default skin, Cyberpunk. */
const SKIN: Record<Theme, string> = { light: 'light', dark: 'cyberpunk' };
const lookName = ({ lang, theme, width, dir }: Look) => `${lang}, ${theme}, ${width}px${dir === 'rtl' ? ', right to left' : ''}`;
const fileName = ({ lang, theme, width, dir }: Look) => `${theme === 'dark' ? 'cyberpunk' : 'light'}-${dir === 'rtl' ? 'rtl' : lang}-${width}`;

const plan = (id: string, provider: SubView['provider'], owner: string, models: { id: string; name: string }[]): SubView =>
  ({ ...SUB, id, provider, label: provider, owner: { id: `p-${id}`, name: owner }, agents: [], fallbacks: [], models });

/* The plans the card names as fallbacks, as Design's fixtures: short names in English, long ones in Russian. */
const FALLBACKS: Record<Lang, SubView[]> = {
  en: [
    plan('s-claude', 'claude', 'Design team', [{ id: 'sonnet', name: 'Sonnet' }, { id: 'review', name: 'Long-context review model' }]),
    plan('s-codex', 'codex', 'Product research', [{ id: 'research', name: 'Long-context research model' }, { id: 'review', name: 'Long-context review model' }]),
    plan('s-glm', 'glm', 'Evening reserve', [{ id: 'review', name: 'Long-context review model' }]),
  ],
  ru: [
    plan('s-claude', 'claude', 'Международная команда проектирования и дизайна', [{ id: 'sonnet', name: 'Модель для подготовки и проверки технических описаний' }, { id: 'review', name: 'Модель для многоязычного анализа и проверки технических описаний с расширенным контекстом' }]),
    plan('s-codex', 'codex', 'Исследовательская команда для обработки больших коллекций документов', [{ id: 'research', name: 'Модель для многоязычного анализа и обобщения исследовательских материалов с расширенным контекстом' }]),
    plan('s-glm', 'glm', 'Проверка интеграций и вечерних запусков', [{ id: 'review', name: 'Модель для пакетной проверки клиентских интеграций' }]),
  ],
};
const CHOSEN = [{ subscription: 's-claude', model: 'sonnet' }, { subscription: 's-codex', model: 'research' }, { subscription: 's-glm', model: null }];
/* One more plan of the company, which Add offers. */
const SPARE = plan('s-agy', 'antigravity', 'Team reserve', []);
/* The card's plan: Ivan's own Kimi, ready on its machine, so its Account block has Run a test and Remove in its title,
   Paste the key and Use for the orchestrator in its rows, as Design's reference. */
const KIMI: SubView = { ...SUB, id: 's-kimi', provider: 'kimi', label: 'Kimi', owner: { id: 'p1', name: 'Ivan' }, agents: [], fallbacks: CHOSEN,
  machines: [{ id: 'm1', hostname: 'example-node-01', status: 'ready', online: true }] };

async function opened(page: Page, look: Look, kimi: SubView = KIMI): Promise<{ card: Locator; errors: string[] }> {
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', m => { if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text()); });
  await page.setViewportSize({ width: look.width, height: 900 });
  await page.addInitScript(({ lang, skin }) => {
    localStorage.setItem('hh-lang', lang);
    localStorage.setItem('hh-theme', skin);
  }, { lang: look.lang, skin: SKIN[look.theme] });
  await serveApi(page);
  await page.route('**/api/subscriptions', route => route.fulfill({ json: { subscriptions: [kimi, ...FALLBACKS[look.lang], SPARE] } }));
  await page.route('**/api/nodes/commands', route => route.fulfill({ json: { commands: [] } }));
  await page.goto('/');
  const t = MESSAGES[look.lang];
  await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.subscriptions, exact: true }).click();
  await page.getByRole('button', { name: t.tables.openCard('Kimi') }).click();
  if (look.dir === 'rtl') await page.evaluate(() => { document.documentElement.dir = 'rtl'; });
  const card = page.getByRole('article', { name: 'Kimi, Ivan' });
  await card.getByRole('tab', { name: new RegExp(`^${t.tables.settings}`) }).click();
  await expect(blockOf(card, t.cards.account)).toBeVisible();
  await page.evaluate(async () => { await document.fonts.ready; });
  return { card, errors };
}

const blockOf = (card: Locator, name: string) => card.getByRole('region', { name, exact: true });

/* What breaks the tab as drawn: a piece out of the card, a name cut or ended in dots, a page wider than its window. */
async function whole(card: Locator): Promise<string[]> {
  return card.evaluate(root => {
    const out: string[] = [];
    const frame = root.getBoundingClientRect();
    const name = (el: Element) => `${el.tagName.toLowerCase()}.${el.className} "${(el.textContent ?? '').trim().slice(0, 40)}"`;
    for (const el of root.querySelectorAll('.cb-blocks :not(.sr, .sr *, option)')) {
      const r = el.getBoundingClientRect();
      if (r.width && (r.left < frame.left - 0.5 || r.right > frame.right + 0.5)) out.push(`${name(el)} stands out of the card`);
    }
    for (const el of root.querySelectorAll('.fallback-name, .model-value, .model-choice, .cb-rows > :is(dt, dd), .cb-block button')) {
      const s = getComputedStyle(el);
      if (s.textOverflow === 'ellipsis') out.push(`${name(el)} ends its words in dots`);
      if (el.scrollWidth > el.clientWidth + 1) out.push(`${name(el)} is cut: ${el.scrollWidth} in ${el.clientWidth}`);
    }
    if (document.documentElement.scrollWidth > innerWidth) out.push(`the page is ${document.documentElement.scrollWidth}px wide in ${innerWidth}`);
    return out;
  });
}

/* How far the words of each model field start from the inside of its frame, on its start side: Design's amendment 1 wants
   the field's padding, 12 px, and nothing before it. */
async function valueStarts(card: Locator): Promise<number[]> {
  return card.locator('.fallback-model.field').evaluateAll(fields => fields.map(field => {
    const frame = field.querySelector<HTMLElement>('select, .model-trigger')!;
    const words = document.createRange();
    words.selectNodeContents(field.querySelector('.model-value bdi')!);
    const text = words.getBoundingClientRect();
    const f = frame.getBoundingClientRect();
    const s = getComputedStyle(frame);
    const rtl = s.direction === 'rtl';
    return Math.round((rtl ? f.right - parseFloat(s.borderRightWidth) - text.right : text.left - f.left - parseFloat(s.borderLeftWidth)) * 10) / 10;
  }));
}

/* A picture of a piece in a window as tall as the page's longest scrolling part, so none of the card scrolls away inside
   the page; the window is given back as it was. */
async function shoot(page: Page, piece: Locator, path: string): Promise<void> {
  const size = page.viewportSize()!;
  const tall = await page.evaluate(() => Math.max(innerHeight, ...[...document.querySelectorAll('*')].map(el => el.getBoundingClientRect().top + el.scrollHeight)));
  await page.setViewportSize({ width: size.width, height: Math.min(8000, Math.ceil(tall)) });
  await piece.screenshot({ path });
  await page.setViewportSize(size);
}

const filledButtons = (card: Locator) => card.locator('.cb-block .btn');
const titleButtons = (card: Locator, name: string) => blockOf(card, name).locator('.cb-acts').first().locator('button');

/* How far the buttons of a block's rows and title stand from the block's end edge, on its end side, each in whole pixels. */
async function ends(card: Locator, selector: string): Promise<number[]> {
  return card.locator(selector).evaluateAll(all => all.map(el => {
    const block = el.closest('.cb-block')!.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    return Math.round(getComputedStyle(el).direction === 'rtl' ? r.left - block.left : block.right - r.right);
  }));
}

const PIECES = {
  account: '.cb-blocks > .cb-block', entry: '.fallback-list > .entry', name: '.fallback-name', model: '.fallback-model.field',
  moves: '.fallback-moves', action: '.cb-block .cb-acts > button', row: '.cb-rows > dd',
};

async function expectFallbackControlPlacement(entry: Locator, layout: 'inline' | 'stacked') {
  const field = await box(entry.locator('.fallback-model :is(select, .model-trigger)'));
  for (const button of await entry.locator('.fallback-moves > button').all()) {
    const action = await box(button);
    if (layout === 'stacked') {
      expect(action.y).toBeGreaterThanOrEqual(field.y + field.height);
      continue;
    }
    const centerDifference = Math.abs(field.y + field.height / 2 - action.y - action.height / 2);
    expect(centerDifference, `${await button.getAttribute('aria-label')} is centered on its model field`).toBeLessThanOrEqual(1);
    if (field.height <= 45) {
      expect(Math.abs(field.y - action.y)).toBeLessThanOrEqual(1);
      expect(Math.abs(field.y + field.height - action.y - action.height)).toBeLessThanOrEqual(1);
    }
  }
}

const FULL: Look[] = [
  ...(['en', 'ru'] as const).flatMap(lang => (['light', 'dark'] as const).flatMap(theme => [1440, 375].map(width => ({ lang, theme, width, dir: 'ltr' as const })))),
  { lang: 'en', theme: 'dark', width: 375, dir: 'rtl' },
  { lang: 'en', theme: 'dark', width: 1440, dir: 'rtl' },
];

for (const look of FULL) {
  test(`the settings of a plan's card with three fallback plans, in ${lookName(look)}`, async ({ page, browserName }, info) => {
    const t = MESSAGES[look.lang];
    const { card, errors } = await opened(page, look);
    const entries = card.locator('.fallback-list > .entry');
    await expect(entries).toHaveCount(3);
    await expect(entries.locator('.fallback-position')).toHaveText(['1', '2', '3']);
    const models = FALLBACKS[look.lang].map((p, i) => p.models!.find(m => m.id === CHOSEN[i]!.model)?.name ?? t.subs.fallbackModel);
    await expect(entries.locator('.model-value')).toHaveText(models);
    expect(await whole(card)).toEqual([]);
    for (const start of await valueStarts(card)) expect(Math.abs(start - 12), `the model's words start ${start}px inside its field`).toBeLessThanOrEqual(1);

    /* Each record's moves stand in one row at the end edge of the block's rows, the edge its title's Add ends on too. */
    const fallbacks = blockOf(card, t.subs.fallbacks);
    await shoot(page, fallbacks, info.outputPath(`fallback-controls-${fileName(look)}-${browserName}.png`));
    for (const entry of await entries.all()) await expectFallbackControlPlacement(entry, look.width === 375 ? 'stacked' : 'inline');
    const rows = await card.locator('.fallback-moves').evaluateAll(groups => groups.map(g => new Set([...g.children].map(b => Math.round(b.getBoundingClientRect().top))).size));
    expect(rows).toEqual([1, 1, 1]);
    const edge = (await ends(card, '.fallback-moves'))[0]!;
    expect(await ends(card, '.fallback-moves')).toEqual([edge, edge, edge]);
    await expect(titleButtons(card, t.subs.fallbacks)).toHaveText([t.subs.fallbackAdd]);

    /* One filled button, Run a test; Remove last in the Account block's title; the row buttons end on its edge. */
    await expect(filledButtons(card)).toHaveText([t.subs.runTest]);
    await expect(titleButtons(card, t.cards.account)).toHaveText([t.subs.runTest, t.subs.remove]);
    const rowEnds = await ends(card, '.cb-rows .cb-end');
    expect(rowEnds).toHaveLength(2);
    const titleEnd = (await ends(card, '.cb-head .cb-acts > .danger'))[0]!;
    for (const end of [...rowEnds, edge]) expect(Math.abs(end - titleEnd), 'on one vertical with the title\'s buttons').toBeLessThanOrEqual(1);
    /* Design's rules for the screen: targets, groups at their end edge, Remove in pink and last. */
    expect.soft(await offences(blockOf(card, t.cards.account), { danger: [t.subs.remove], groups: '.cb-acts', target: look.width === 375 ? 44 : 32 })).toEqual([]);

    const measured: Measured[] = [{ browser: browserName, look: lookName(look), screen: 'plan card, three fallback plans', sizes: await sizes(card, PIECES) }];
    writeFileSync(info.outputPath('sizes.json'), JSON.stringify(measured));
    await shoot(page, card, info.outputPath(`card-full-${fileName(look)}-${browserName}.png`));
    expect(errors).toEqual([]);
  });
}

/* Where the last character of each hint of the card stands on its line: its sentences are English or Russian, which run left
   to right, so that end is the right side of the line, after the last word, on a page of either direction. A page that runs
   right to left must not put the full stop or the closing bracket of such a sentence before its first word (#1482). */
async function hintEnds(card: Locator): Promise<{ text: string; atEnd: boolean }[]> {
  const ends = await card.evaluate(root => [...root.querySelectorAll('.cb-note, .cb-empty span')].map(el => {
    const texts: Text[] = [];
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) if ((node as Text).data.trim()) texts.push(node as Text);
    const last = texts.at(-1)!;
    const at = last.data.trimEnd().length - 1;
    const mark = document.createRange();
    mark.setStart(last, at);
    mark.setEnd(last, at + 1);
    const glyph = mark.getBoundingClientRect();
    const whole = document.createRange();
    whole.selectNodeContents(el);
    const line = [...whole.getClientRects()].filter(r => r.width > 0 && r.bottom > glyph.top + 1 && r.top < glyph.bottom - 1);
    return { text: (el.textContent ?? '').trim(), atEnd: glyph.right >= Math.max(...line.map(r => r.right)) - 1 };
  }));
  return ends.sort((a, b) => a.text.localeCompare(b.text));
}

for (const look of [...FULL.filter(look => look.dir === 'rtl'), { lang: 'en', theme: 'light', width: 1440, dir: 'ltr' }, { lang: 'ru', theme: 'light', width: 375, dir: 'ltr' }] as Look[]) {
  test(`ends each hint of the card with its last character after its last word, in ${lookName(look)}`, async ({ page }) => {
    const t = MESSAGES[look.lang];
    const { card, errors } = await opened(page, look);
    expect(await hintEnds(card)).toEqual([{ text: t.subs.fallbacksHint, atEnd: true }]);
    await card.getByRole('tab', { name: new RegExp(`^${t.cards.tabs.employees}`) }).click();
    expect(await hintEnds(card)).toEqual([{ text: t.cards.noAgentsHint, atEnd: true }]);
    expect(errors).toEqual([]);
  });
}

const EMPTY = FULL.filter(look => look.dir === 'ltr');

for (const look of EMPTY) {
  test(`the settings of a plan's card with no fallback plan named, in ${lookName(look)}`, async ({ page, browserName }, info) => {
    const t = MESSAGES[look.lang];
    const { card, errors } = await opened(page, look, { ...KIMI, fallbacks: [] });
    const block = blockOf(card, t.subs.fallbacks);
    /* The rule that any plan with room serves stands in place of the explanation and the list. */
    await expect(block.locator('.cb-note')).toHaveText([t.subs.fallbacksAny]);
    await expect(block.locator('ol')).toHaveCount(0);
    await expect(titleButtons(card, t.subs.fallbacks)).toHaveText([t.subs.fallbackAdd]);
    expect(await whole(card)).toEqual([]);
    await expect(filledButtons(card)).toHaveText([t.subs.runTest]);
    const measured: Measured[] = [{ browser: browserName, look: lookName(look), screen: 'plan card, no fallback plan', sizes: await sizes(card, PIECES) }];
    writeFileSync(info.outputPath('sizes.json'), JSON.stringify(measured));
    await shoot(page, card, info.outputPath(`card-empty-${fileName(look)}-${browserName}.png`));
    expect(errors).toEqual([]);
  });
}

for (const width of [1440, 375]) {
  const look: Look = { lang: 'en', theme: 'light', width, dir: 'ltr' };

  /* Offline, the plan runs no test, but it still goes to the orchestrator from its account and takes a pasted key above
     its employees, as it did before its tabs (#2249). */
  test(`offers no test while the plan is offline, still the orchestrator and Paste the key, and fills no other button, in ${lookName(look)}`, async ({ page }) => {
    const { card, errors } = await opened(page, look, { ...KIMI, online: false });
    await expect(titleButtons(card, en.cards.account)).toHaveText([en.subs.remove]);
    await expect(filledButtons(card)).toHaveCount(0);
    await expect(blockOf(card, en.cards.account).getByRole('button', { name: en.subs.useForOrchestratorLabel('Kimi'), exact: true })).toBeVisible();
    await card.getByRole('tab', { name: new RegExp(`^${en.cards.tabs.employees}`) }).click();
    await expect(card.getByRole('button', { name: en.subs.pasteKeyLabel('Kimi'), exact: true })).toBeVisible();
    expect(errors).toEqual([]);
  });

  test(`asks before removing under the account, and gives the focus back to Remove on cancel, in ${lookName(look)}`, async ({ page, browserName }, info) => {
    const { card, errors } = await opened(page, look);
    const account = blockOf(card, en.cards.account);
    const remove = account.getByRole('button', { name: en.subs.removeLabel('Kimi'), exact: true });
    await remove.focus();
    await page.keyboard.press('Enter');
    await expect(account.getByText(en.subs.removeAsk('Kimi'))).toBeVisible();
    const cancel = account.getByRole('button', { name: en.common.cancel, exact: true });
    await expect(cancel).toBeFocused();
    const [rows, asked] = [await box(account.locator('.cb-rows')), await box(account.locator('.ask'))];
    expect(asked.y, 'the question stands under the rows').toBeGreaterThanOrEqual(rows.y + rows.height - 1);
    await account.screenshot({ path: info.outputPath(`remove-question-${fileName(look)}-${browserName}.png`) });
    await page.keyboard.press('Enter');
    await expect(account.locator('.ask')).toHaveCount(0);
    await expect(remove).toBeFocused();
    expect(errors).toEqual([]);
  });

  test(`shows the focus on every control of the tab, in the order of the card, in ${lookName(look)}`, async ({ page, browserName }, info) => {
    const { card, errors } = await opened(page, look);
    await card.getByRole('tabpanel').focus();
    const seen: string[] = [];
    for (let i = 0; i < 24; i++) {
      await page.keyboard.press('Tab');
      const inside = await page.evaluate(() => Boolean(document.activeElement?.closest('.cb-blocks')));
      if (!inside) break;
      const named = await page.evaluate(() => document.activeElement!.getAttribute('aria-label') ?? (document.activeElement as HTMLInputElement).labels?.[0]?.textContent ?? document.activeElement!.textContent ?? '');
      /* Past the page's last control Firefox leaves the focus where it was, as it goes to the browser's own bar. */
      if (named === seen.at(-1)) break;
      seen.push(named);
      expect(await focusRing(page), `the ring of ${named}`).toBe('ring');
      if (named === en.subs.fallbackModelLabel('Codex, Product research')) await page.locator(':focus').evaluate(el => el.closest('.entry')!.scrollIntoView({ block: 'center' }));
      if (named === en.subs.fallbackModelLabel('Codex, Product research') || named === en.subs.runTestLabel('Kimi')) {
        const at = (await page.locator(':focus').boundingBox())!;
        await page.screenshot({ path: info.outputPath(`focus-${named === en.subs.runTestLabel('Kimi') ? 'run-test' : 'model'}-${fileName(look)}-${browserName}.png`),
          clip: { x: Math.max(0, at.x - 16), y: Math.max(0, at.y - 16), width: Math.min(look.width - Math.max(0, at.x - 16), at.width + 32), height: at.height + 32 } });
      }
    }
    expect(seen).toEqual([
      en.subs.runTestLabel('Kimi'), en.subs.removeLabel('Kimi'), en.subs.pasteKeyLabel('Kimi'), en.subs.useForOrchestratorLabel('Kimi'),
      en.subs.fallbackAddLabel('Kimi, Ivan'),
      en.subs.fallbackModelLabel('Claude, Design team'), en.subs.fallbackDownLabel('Claude, Design team'), en.subs.fallbackRemoveLabel('Claude, Design team'),
      en.subs.fallbackModelLabel('Codex, Product research'), en.subs.fallbackUpLabel('Codex, Product research'), en.subs.fallbackDownLabel('Codex, Product research'), en.subs.fallbackRemoveLabel('Codex, Product research'),
      en.subs.fallbackModelLabel('GLM, Evening reserve'), en.subs.fallbackUpLabel('GLM, Evening reserve'), en.subs.fallbackRemoveLabel('GLM, Evening reserve'),
      en.subs.shareLabel('Kimi'), en.subs.turnLimit,
    ]);
    expect(errors).toEqual([]);
  });
}

test('opens the whole names of long models as radio buttons under the field, in ru, light, 375px', async ({ page, browserName }, info) => {
  const look: Look = { lang: 'ru', theme: 'light', width: 375, dir: 'ltr' };
  const saved: unknown[] = [];
  const { card, errors } = await opened(page, look);
  await page.route('**/api/subscriptions/s-kimi', async route => {
    saved.push(route.request().postDataJSON());
    return route.fulfill({ json: { subscription: { ...KIMI, ...(route.request().postDataJSON() as object) } } });
  });
  const name = 'Claude, Международная команда проектирования и дизайна';
  const field = card.getByRole('button', { name: ru.subs.fallbackModelLabel(name), exact: true });
  await field.click();
  const group = card.getByRole('group', { name: ru.subs.fallbackModelLabel(name), exact: true });
  await expect(group.getByRole('radio')).toHaveCount(3);
  await expectFallbackControlPlacement(card.locator('.fallback-list > .entry').first(), 'stacked');
  expect(await whole(card)).toEqual([]);
  await group.scrollIntoViewIfNeeded();
  await card.locator('.fallback-list > .entry').first().screenshot({ path: info.outputPath(`model-list-${fileName(look)}-${browserName}.png`) });
  await group.getByText('Модель для многоязычного анализа и проверки технических описаний с расширенным контекстом').click();
  await expect.poll(() => saved).toEqual([{ fallbacks: [{ subscription: 's-claude', model: 'review' }, CHOSEN[1], CHOSEN[2]] }]);
  await expect(field).toBeFocused();
  await expect(group).toHaveCount(0);
  expect(errors).toEqual([]);
});
