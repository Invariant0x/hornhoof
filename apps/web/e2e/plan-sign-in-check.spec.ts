import { copyFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test, type Locator, type Page, type TestInfo } from '@playwright/test';
import type { SubView } from '../src/types';
import { box, serveApi, serveOwnerKey } from './api';

/* #2436: the card of a plan whose node finds no sign-in says what that node's check said, on which machine and when,
   where to sign in and that a sign-in in a browser or an app does not count, and how many turns wait for it; its row in
   the list says how many wait too. A node that has said nothing since Hornhoof started is not checked yet, with no time.
   In a real browser, as jsdom lays out nothing; the pictures go to Design where HH_2436_SHOTS names a folder. */

const MAC = 'dev-mac';
const CHECKED = '2026-12-09T08:30:00.000Z';
const BASE: SubView = {
  id: 's-claude', provider: 'claude', kind: 'personal', label: 'Claude', status: 'needs_login', online: true, last4: null,
  owner: { id: 'p1', name: 'Ivan' }, place: { kind: 'company', id: null, name: 'Whole company' },
  machines: [{ id: 'm1', hostname: MAC, status: 'needs_login', online: true, checkedAt: CHECKED, hostOnline: true }], limits: null, budget: null, isOrchestrator: false,
  accounts: [], tier: null, accountsDiffer: false, signedInOnce: true, leaseMachine: null, agents: [], signInWaits: 37,
};
/* Its node has said nothing to this Hornhoof since it started: not checked yet, and nothing waits on it. */
const UNCHECKED: SubView = { ...BASE, id: 's-codex', provider: 'codex', label: 'Codex', signInWaits: 0, machines: [{ ...BASE.machines[0]!, id: 'm2', hostname: 'dev-laptop', checkedAt: null }] };

const WORDS = {
  en: { tab: 'Subscriptions & API', open: 'Open the card of ', machines: 'Machines', checked: `The plan's node on ${MAC} checked the sign-in at`,
    where: `Sign in to Claude on ${MAC} with the Sign in button of this card. A sign-in in a browser or in the desktop app does not count.`,
    waits: '37 turns wait for this sign-in.', listed: '37 turns wait', unchecked: "The plan's node on dev-laptop has not checked the sign-in since Hornhoof started.", notYet: 'Not yet since Hornhoof started' },
  ru: { tab: 'Подписки и API', open: 'Открыть карточку ', machines: 'Машины', checked: `Нода плана на ${MAC} проверила вход`,
    where: `Войдите в Claude на ${MAC} кнопкой «Войти» этой карточки. Вход в браузере или в настольном приложении не считается.`,
    waits: 'Этого входа ждут: 37 ходов в очереди.', listed: 'в очереди 37 ходов', unchecked: 'Нода плана на dev-laptop еще не проверяла вход с запуска Hornhoof.', notYet: 'Еще нет с запуска Hornhoof' },
};

async function servePlans(page: Page) {
  await serveApi(page);
  await page.route('**/api/version', route => route.fulfill({ json: { version: '0.5.0', commit: 'task-2436' } }));
  await page.route('**/api/updates', route => route.fulfill({ json: { current: { version: '0.5.0', commit: 'task-2436' }, available: false, latest: null, updater: { status: null, waiting: null } } }));
  await page.route('**/api/subscriptions', route => route.fulfill({ json: { subscriptions: [BASE, UNCHECKED] } }));
  await page.route('**/api/nodes/commands', route => route.fulfill({ json: { commands: [] } }));
  await serveOwnerKey(page);
}

/* Nothing in the card sticks out of it. */
async function inside(card: Locator) {
  const frame = await box(card);
  for (const inner of await card.locator('p, dd, .cb-acts').all()) {
    const b = await box(inner);
    expect(b.x + b.width).toBeLessThanOrEqual(frame.x + frame.width + 1);
  }
}

async function shoot(target: Locator, name: string, info: TestInfo) {
  const path = info.outputPath(name);
  await target.screenshot({ path });
  const shots = process.env.HH_2436_SHOTS;
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  copyFileSync(path, join(shots, name));
}

for (const lang of ['en', 'ru'] as const) {
  for (const theme of ['light', 'dark'] as const) {
    for (const width of [1440, 375]) {
      test(`a plan that is not signed in says which node checked it, when, where to sign in and who waits, in ${lang}, ${theme}, at ${width}px`, async ({ page }, info) => {
        const words = WORDS[lang];
        const look = `${lang}-${theme}-${width}`;
        await page.setViewportSize({ width, height: 900 });
        await page.addInitScript(({ lang, theme }) => {
          localStorage.setItem('hh-lang', lang);
          localStorage.setItem('hh-theme', theme);
        }, { lang, theme });
        const errors: string[] = [];
        page.on('pageerror', error => errors.push(error.message));
        page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
        await servePlans(page);
        await page.goto('/');
        await page.getByRole('button', { name: words.tab, exact: true }).click();
        const row = page.getByRole('row', { name: /^Claude\b/ });
        if (width > 600) {
          await expect(row).toContainText(words.listed);
          /* The state keeps its own width with the count under it, as it has without one. */
          const [state, other] = [await box(row.locator('.status')), await box(page.getByRole('row', { name: /^Codex\b/ }).locator('.status'))];
          expect(Math.abs(state.width - other.width)).toBeLessThanOrEqual(1);
          await shoot(page.locator('table'), `2436-list-${look}.png`, info);
        }
        await page.getByRole('button', { name: `${words.open}Claude` }).click();
        await page.getByRole('button', { name: `${words.open}Codex` }).click();
        const claude = page.getByRole('article', { name: 'Claude, Ivan' });
        const codex = page.getByRole('article', { name: 'Codex, Ivan' });

        /* Not signed in, with the check, the place and the turns that wait. */
        const lead = claude.locator('.cb-lead');
        await expect(lead).toContainText(words.checked);
        await expect(lead).toContainText(words.where);
        await expect(lead).toContainText(words.waits);
        await inside(claude);
        await shoot(claude, `2436-waiting-${look}.png`, info);
        await claude.getByRole('tab', { name: new RegExp(`^${words.machines}`) }).click();
        await expect(claude.getByRole('region', { name: MAC })).toBeVisible();
        await inside(claude);
        await shoot(claude, `2436-machines-${look}.png`, info);

        /* Not checked yet since Hornhoof started: no time at all. */
        await expect(codex.locator('.cb-lead')).toContainText(words.unchecked);
        await codex.getByRole('tab', { name: new RegExp(`^${words.machines}`) }).click();
        await expect(codex.getByRole('region', { name: 'dev-laptop' })).toContainText(words.notYet);
        await codex.scrollIntoViewIfNeeded();
        await inside(codex);
        await shoot(codex, `2436-unchecked-${look}.png`, info);
        expect(errors).toEqual([]);
      });
    }
  }
}
