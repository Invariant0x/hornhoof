import { join } from 'node:path';
import { expect, test, type Locator, type Page, type TestInfo } from '@playwright/test';
import { LANGUAGES, type ShippedLanguage, type Messages } from '../src/i18n';
import { en } from '../src/i18n/en';
import { ru } from '../src/i18n/ru';
import type { MachineView, Org, SubView } from '../src/types';
import { BUILTIN_SKINS, type BuiltinSkinId } from '../src/skins/registry';
import { ME, serveApi } from './api';
import { openCardTab } from './machine-card-tabs';

/* #2161: the machine, the plan's node on it and the last contact each say their own on Machines and on Subscriptions. On
   node-a, a machine on the line, Claude's node is connected and ready and Codex's is not; node-b is not on the line, its
   last contact known. Each state reads whole in its row, the page has no sideways scroll, and a picture of each view goes
   to the run's folder for Design. */
test.describe.configure({ timeout: 0 });

const NOW = Date.parse('2026-11-24T18:00:00.000Z');
const SEEN = '2026-11-24T16:12:00.000Z';
const WORDS: Record<ShippedLanguage, Messages> = { en, ru };
const READS: Record<ShippedLanguage, 'left' | 'right'> = { en: 'left', ru: 'left' };

const rankedLocales = LANGUAGES.map(({ id }) => {
  const t = WORDS[id];
  const text = [t.subs.states.ready, t.subs.states.not_connected, t.subs.states.offline, t.machines.online, t.machines.noConnection, t.subs.lastContact];
  return { id, length: text.join('').length };
}).sort((a, b) => a.length - b.length);
const TEST_LOCALES = [...new Set([rankedLocales[0]!.id, rankedLocales.at(-1)!.id, ...LANGUAGES.map(l => l.id).filter(id => READS[id] === 'right')])];

const machine = (id: string, hostname: string, online: boolean, plans: MachineView['plans']): MachineView => ({
  id, hostname, os: 'linux', arch: 'x86_64', owner: { id: 'p1', name: 'Ivan' }, online, lastSeenAt: online ? null : SEEN, plans,
  load: null, lendsTests: false, running: { agents: [], parts: [] },
});
const MACHINES: MachineView[] = [
  machine('m1', 'node-a', true, [{ id: 's-claude', provider: 'claude', status: 'ready', online: true }, { id: 's-codex', provider: 'codex', status: 'ready', online: false }]),
  machine('m2', 'node-b', false, [{ id: 's-claude', provider: 'claude', status: 'ready', online: false }]),
];
/* #2162: twin-box keeps a copy of the company's data in a server install, which is on the line, and runs Claude's node
   in the core of the machine it joined as, which is not: one computer, which the server proved, so one row. */
const TWIN: MachineView[] = [
  ...MACHINES,
  { ...machine('d1', 'twin-box', true, []), serverInstall: true, sameComputer: 'm3' },
  machine('m3', 'twin-box', false, [{ id: 's-claude', provider: 'claude', status: 'ready', online: false }]),
];
const PLAN_BASE: Omit<SubView, 'id' | 'provider' | 'label' | 'status' | 'online' | 'machines'> = {
  kind: 'personal', last4: null, tier: null, owner: { id: 'p1', name: 'Ivan' }, place: { kind: 'company', id: null, name: 'Whole company' }, limits: null, limitsUpdatedAt: null,
  budget: null, isOrchestrator: false, accounts: [], accountsDiffer: false, signedInOnce: true, leaseMachine: null, agents: [],
};
const NODE_A = { id: 'm1', hostname: 'node-a', hostOnline: true, hostLastSeenAt: new Date(NOW).toISOString() };
const NODE_B = { id: 'm2', hostname: 'node-b', status: 'ready' as const, online: false, hostOnline: false, hostLastSeenAt: SEEN };
const PLANS: SubView[] = [
  { ...PLAN_BASE, id: 's-claude', provider: 'claude', label: 'Claude', status: 'ready', online: true, machines: [
    { ...NODE_A, status: 'ready', online: true },
    NODE_B,
  ] },
  { ...PLAN_BASE, id: 's-codex', provider: 'codex', label: 'Codex', status: 'ready', online: false, machines: [{ ...NODE_A, status: 'ready', online: false }] },
  { ...PLAN_BASE, id: 's-kimi', provider: 'kimi', label: 'Kimi', status: 'ready', online: false, machines: [NODE_B] },
];

async function openScreen(page: Page, language: ShippedLanguage, skin: BuiltinSkinId, width: number, tab: 'machines' | 'subscriptions', machines = MACHINES): Promise<Locator> {
  await page.setViewportSize({ width, height: 1000 });
  await page.clock.install({ time: NOW });
  await serveApi(page);
  await page.addInitScript(({ language, skin }) => {
    localStorage.setItem('hh-lang', language);
    localStorage.setItem('hh-theme', skin);
  }, { language, skin });
  const org: Org = { company: ME.company, orchestrator: null, agents: { total: 0, working: 0 }, people: [], departments: [] };
  await page.route('**/api/org', route => route.fulfill({ json: org }));
  await page.route('**/api/machines', route => route.fulfill({ json: { machines, builtin: null, priority: false, move: null, canMove: false, copies: null } }));
  await page.route('**/api/subscriptions', route => route.fulfill({ json: { subscriptions: PLANS } }));
  await page.route('**/api/nodes/commands', route => route.fulfill({ json: { commands: [] } }));
  await page.route('**/api/machines/access', route => route.fulfill({ json: { views: [] } }));
  await page.goto('/');
  await page.getByRole('navigation').getByRole('button', { name: WORDS[language].shell.tabs[tab], exact: true }).click();
  const table = page.locator('table:not([aria-busy="true"] table)');
  await expect(table).toBeVisible();
  await expect(table.locator('tbody tr.rm').first()).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  return table;
}

/* The states shown in a part of the page, each whole inside the page's width. */
async function statesIn(scope: Locator, page: Page): Promise<string[]> {
  const states = scope.locator('.status');
  await expect(states.first()).toBeVisible();
  const width = page.viewportSize()!.width;
  const said: string[] = [];
  for (const state of await states.all()) {
    if (!(await state.isVisible())) continue;
    await state.scrollIntoViewIfNeeded();
    const box = (await state.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(width);
    expect(await state.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
    said.push((await state.textContent())!.trim());
  }
  return said;
}

const noSideScroll = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);

function shot(info: TestInfo, name: string): string {
  const file = `machine-node-states-${name}.png`;
  return process.env.HH_OUT ? join(process.env.HH_OUT, file) : info.outputPath(file);
}

for (const language of TEST_LOCALES) for (const { id: skin } of BUILTIN_SKINS) for (const width of [1440, 375]) {
  const look = `${language} ${skin === 'light' ? 'light' : `dark ${skin}`} ${width}`;
  const name = `${language}-${skin === 'light' ? 'light' : skin === 'cyberpunk' ? 'dark' : skin}-${width}`;

  test(`Machines tells a plan's node that is not connected from a machine that is offline ${look}`, async ({ page }, info) => {
    const t = WORDS[language];
    const table = await openScreen(page, language, skin, width, 'machines');
    expect(await statesIn(table, page)).toEqual([t.machines.online, t.machines.noConnection]);
    for (const [hostname, states] of [['node-a', [t.subs.states.ready, t.subs.states.not_connected]], ['node-b', [t.subs.states.offline]]] as const) {
      const card = page.getByRole('article', { name: hostname, exact: true });
      if (!(await card.isVisible())) await page.getByRole('button', { name: t.tables.openCard(hostname), exact: true }).click();
      const plans = await openCardTab(card, t, 'plans');
      expect(await statesIn(plans, page)).toEqual(states);
      expect(await noSideScroll(page)).toBe(true);
      await card.screenshot({ path: shot(info, `machines-${hostname}-${name}`) });
    }
  });

  test(`Machines shows a server install and the machine of its computer as one row (#2162) ${look}`, async ({ page }, info) => {
    const t = WORDS[language];
    await openScreen(page, language, skin, width, 'machines', TWIN);
    await expect(page.getByRole('button', { name: t.tables.openCard('twin-box'), exact: true })).toHaveCount(1);
    const card = page.getByRole('article', { name: 'twin-box', exact: true });
    if (!(await card.isVisible())) await page.getByRole('button', { name: t.tables.openCard('twin-box'), exact: true }).click();
    const settings = await openCardTab(card, t, 'settings');
    const roles = settings.getByText(t.machines.bothRoles, { exact: true });
    await roles.scrollIntoViewIfNeeded();
    const box = (await roles.boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    expect(await noSideScroll(page)).toBe(true);
    await card.screenshot({ path: shot(info, `machines-twin-settings-${name}`) });
    expect(await statesIn(await openCardTab(card, t, 'plans'), page)).toEqual([t.subs.states.not_connected]);
    expect(await noSideScroll(page)).toBe(true);
  });

  test(`Subscriptions says each machine and the plan's node on it apart ${look}`, async ({ page }, info) => {
    const t = WORDS[language];
    const table = await openScreen(page, language, skin, width, 'subscriptions');
    expect(await statesIn(table, page)).toEqual([t.subs.states.offline, t.subs.states.not_connected, t.subs.states.ready]);
    expect(await noSideScroll(page)).toBe(true);
    await page.screenshot({ path: shot(info, `subscriptions-list-${name}`), fullPage: true });
    for (const [plan, facts] of [['Codex', [t.machines.online, t.subs.states.not_connected]], ['Claude', [t.machines.online, t.subs.states.ready, t.machines.noConnection, t.subs.states.offline]]] as const) {
      const card = page.getByRole('article', { name: `${plan}, Ivan`, exact: true });
      if (!(await card.isVisible())) await page.getByRole('button', { name: t.tables.openCard(plan), exact: true }).click();
      const tab = card.getByRole('tab', { name: new RegExp(`^${t.cards.tabs.machines}`) });
      await tab.click();
      await expect(tab).toHaveAttribute('aria-selected', 'true');
      const panel = card.getByRole('tabpanel');
      expect(await statesIn(panel, page)).toEqual(facts);
      if (plan === 'Claude') {
        await expect(panel.getByText(t.subs.lastContact, { exact: true })).toBeVisible();
        const formatted = new Intl.DateTimeFormat(language, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(SEEN));
        await expect(panel.getByText(formatted, { exact: true })).toBeVisible();
      }
      expect(await noSideScroll(page)).toBe(true);
      await card.screenshot({ path: shot(info, `subscriptions-${plan.toLowerCase()}-${name}`) });
    }
  });
}
