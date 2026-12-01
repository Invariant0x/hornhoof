import { expect, test, type Locator, type Page } from '@playwright/test';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import { snapshotFromOrg } from '../src/world/org-fallback';
import { subscriptionShare } from '@hornhoof/protocol/world';
import { SUB } from './agent-window-api';
import { ME, serveApi } from './api';
const P = 'after';
/* A picture script only: a limit so a step that never comes names itself. */
test.describe.configure({ timeout: 120_000 });
const at = (h: number) => new Date(Date.now() + h * 3_600_000).toISOString();
/* The pictures' resets stand half a step past the words they read, so every screen says the same however long it takes to draw. */
const win = (name: string, utilization: number | null, resetsAt: string | null) => ({ name, utilization, resetsAt });
function plan() {
  const gemini = { name: 'Gemini Models', about: 'Models within this group: Gemini Flash, Gemini Pro', status: 'allowed', windows: [win('five_hour', 0.01, at(4.61)), win('seven_day', 0.04, at(162.5))], complete: true };
  /* The five hours switched off with no reset, as the node tells it after the change. */
  const five = win('five_hour', null, null);
  const others = { name: 'Claude and GPT models', about: 'Models within this group: Claude Opus, Claude Sonnet, GPT-OSS', status: 'rejected', windows: [five, win('seven_day', 1, at(28.5))], complete: true };
  const agents = ['claude-opus-5-5', 'claude-opus-5-5', 'claude-sonnet-5-5', 'gemini-4-argon'].map((model, i) => ({ id: `a${i}`, canOpen: true, name: `Agent ${i + 1}`, busy: false, title: null, department: null, provider: 'antigravity', model, since: null, task: null, withCeo: false }));
  return { ...SUB, id: 's-agy', provider: 'antigravity', label: 'Antigravity', status: 'ready', online: true, owner: { id: 'p1', name: 'Owner' }, agents, fallbacks: [], models: [], machines: [{ id: 'm1', hostname: 'example-node-01', status: 'ready', online: true }], limits: { status: 'rejected', windows: others.windows, complete: true, groups: [gemini, others] }, limitsUpdatedAt: at(0) };
}
async function start(page: Page, lang: 'en' | 'ru', width: number, theme = 'cyberpunk') {
  await page.setViewportSize({ width, height: 900 });
  await page.addInitScript(([l, th]) => { localStorage.setItem('hh-lang', l!); localStorage.setItem('hh-theme', th!); }, [lang, theme]);
  await serveApi(page);
}
async function shoot(page: Page, piece: Locator, name: string, height = 2400) {
  await page.evaluate(() => document.fonts.ready);
  const size = page.viewportSize()!;
  await page.setViewportSize({ width: size.width, height });
  await piece.screenshot({ path: `${process.env.HH_OUT}/${P}-${name}.png`, animations: 'disabled' });
  await page.setViewportSize(size);
}
const LOOKS = [['en', 1440], ['ru', 1440], ['en', 375], ['ru', 375]] as const;
for (const [lang, width] of LOOKS) {
  test(`list and card ${lang} ${width}`, async ({ page }) => {
    await start(page, lang, width);
    await page.route('**/api/subscriptions', r => r.fulfill({ json: { subscriptions: [plan()] } }));
    await page.route('**/api/nodes/commands', r => r.fulfill({ json: { commands: [] } }));
    await page.goto('/');
    const t = DICTIONARIES[lang];
    await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.subscriptions, exact: true }).click();
    const open = page.getByRole('button', { name: t.tables.openCard('Antigravity') });
    const row = page.getByRole('row').filter({ has: open });
    await expect(row).toContainText(/models/i);
    await shoot(page, row, `row-${lang}-${width}`);
    await open.click();
    const card = page.getByRole('article', { name: /^Antigravity, / });
    await expect(card).toContainText('Claude and GPT models');
    await shoot(page, card, `card-${lang}-${width}`);
  });
  test(`map card ${lang} ${width}`, async ({ page }) => {
    /* Only a theme with a world draws the city. */
    await start(page, lang, width, 'egypt');
    await page.goto('/');
    const org = await page.evaluate(() => fetch('/api/org').then(r => r.json()));
    org.company = { ...ME.company, theme: 'egypt' };
    const shown = plan();
    org.orchestrator = { ...org.orchestrator, model: 'claude-opus-5-5', subscription: shown };
    await page.route('**/api/me', r => r.fulfill({ json: { ...ME, company: org.company } }));
    await page.route('**/api/org', r => r.fulfill({ json: org }));
    /* The snapshot as the server gives it: the plan's share and the employees its card lists, who stand on the map. */
    const base = snapshotFromOrg(org);
    const agents = shown.agents.map(a => ({ ...base.orchestrator!, id: a.id, name: a.name, kind: 'worker' as const, model: a.model, subscriptionId: shown.id }));
    const subscriptions = base.subscriptions.map(s => ({ ...s, share: subscriptionShare({ ...shown, provider: 'antigravity' } as never), agents: shown.agents.map(a => ({ id: a.id, name: a.name })) }));
    const snapshot = { ...base, orchestrator: { ...base.orchestrator!, subscriptionId: null }, agents, subscriptions };
    await page.route('**/api/world/state', r => r.fulfill({ json: snapshot }));
    await page.reload();
    await expect(page.locator('[data-world-canvas="egypt"]')).toBeVisible();
    await page.waitForFunction(() => (window as never as { __WORLD_PRODUCT__?: { getBuildings(): unknown[] } }).__WORLD_PRODUCT__?.getBuildings().length);
    await page.evaluate(() => (window as never as { __WORLD_PRODUCT__: { selectBuildingByKind(k: string, i: number): unknown } }).__WORLD_PRODUCT__.selectBuildingByKind('supply', 0));
    const card = page.getByTestId('world-side-card');
    await expect(card).toHaveAttribute('data-card-kind', 'subscription');
    await expect(card.getByTestId('world-sub-remaining')).toContainText('100%');
    await expect(card.locator('li')).toHaveCount(4);
    await shoot(page, card, `map-card-${lang}-${width}`, 900);
  });
}
