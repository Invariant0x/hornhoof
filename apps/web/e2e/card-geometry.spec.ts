/// <reference types="node" />
import type { DiskReport } from '@hornhoof/protocol';
import { mkdirSync } from 'node:fs';
import { expect, test, type Locator, type Page, type TestInfo } from '@playwright/test';
import { en } from '../src/i18n/en';
import { ru } from '../src/i18n/ru';
import type { ConnectionHistory, MachineView, Org, RunningAgent, SubView, TokenPeriods, TokenSum } from '../src/types';
import { serveApi, serveOwnerKey } from './api';

/* The cards of a machine and of a plan in every state Design's mockup of #2223 draws (variant A), with its made-up
   company, in English and Russian at a desk and on a phone: no word of a card leaves its frame or is cut, nothing of a
   card leaves it and the page never scrolls sideways. Each picture of a card is kept under the name of the mockup's own
   picture, in the folder SHOTS names when it is set, so Design compares them side by side. */

test.describe.configure({ timeout: 0 });

const SHOTS = process.env.SHOTS;
const NOW = Date.parse('2026-11-30T12:00:00.000Z');
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();
const ahead = (minutes: number) => new Date(NOW + minutes * 60_000).toISOString();
const GIB = 1024 ** 3;
const gb = (n: number) => Math.round(n * 1e9);
const messages = { en, ru };

type Lang = 'en' | 'ru';
type Width = 1440 | 1366 | 1280 | 1024 | 375;
type Shot = { card: 'machine' | 'plan'; tab: string; state: string; lang: Lang; width: Width };
const nameOf = (s: Shot) => `${s.card}-${s.tab}-${s.state}-${s.lang}-${s.width}`;

/* The mockup's own list of pictures. */
function shots(): Shot[] {
  const out: Shot[] = [];
  const add = (card: Shot['card'], tab: string, state: string, lang: Lang, width: Width) => out.push({ card, tab, state, lang, width });
  for (const lang of ['en', 'ru'] as const) for (const width of [1440, 375] as const) {
    for (const tab of ['people', 'resources', 'plans', 'settings', 'link']) add('machine', tab, 'ok', lang, width);
    for (const tab of ['people', 'usage', 'machines', 'settings']) add('plan', tab, 'ok', lang, width);
    for (const state of ['zero', 'one', 'thirty', 'offline']) add('machine', 'people', state, lang, width);
    add('machine', 'resources', 'problem', lang, width);
  }
  for (const card of ['machine', 'plan'] as const) for (const width of [1366, 1280, 1024] as const) add(card, 'settings', 'ok', 'ru', width);
  for (const [tab, state] of [['settings', 'problem'], ['resources', 'offline'], ['settings', 'offline'], ['link', 'offline']] as const) add('machine', tab, state, 'en', 1440);
  for (const [tab, state] of [['people', 'limit'], ['people', 'login'], ['machines', 'login']] as const) {
    add('plan', tab, state, 'en', 1440);
    add('plan', tab, state, 'ru', 375);
  }
  return out;
}

const OWNER = { id: 'p1', name: 'Ivan Korol' };
const COMPANY = { kind: 'company' as const, id: null, name: 'Whole company' };

type Who = { name: string; role: string | null; model: string; effort: string; provider: RunningAgent['provider']; task?: number | 'you'; minutes?: number };
type Group = { dept: string | null; people: Who[] };

function company(lang: Lang) {
  const L = (inEnglish: string, inRussian: string) => (lang === 'ru' ? inRussian : inEnglish);
  const person = (name: string, role: string | null, model: string, effort: string, provider: Who['provider'], task?: Who['task'], minutes?: number): Who => ({ name, role, model, effort, provider, task, minutes });
  const orch = person(L('Orchestrator', 'Оркестратор'), null, 'Opus', 'xhigh', 'claude', 'you', 3);
  const head = person(L('Head of development', 'Руководитель разработки'), null, 'Opus', 'high', 'claude');
  const copy = L('Copywriter', 'Копирайтер');
  const search = L('Search specialist', 'Поисковый аналитик');
  const marketing: Who[] = [
    person(L('Voice Reviewer (temp, LinkedIn)', 'Редактор голоса (временный, LinkedIn)'), L('Editor', 'Редактор'), 'Gemini 4 Carbon', 'high', 'antigravity', 2218, 14),
    person(L('Ghostwriter B (temp, LinkedIn)', 'Гострайтер B (временный, LinkedIn)'), copy, 'Gemini 4 Carbon', 'high', 'antigravity'),
    person(L('Ghostwriter C (temp, LinkedIn)', 'Гострайтер C (временный, LinkedIn)'), copy, 'Gemini 4 Carbon', 'high', 'antigravity'),
    person(L('LinkedIn Researcher 1 (temp)', 'Исследователь LinkedIn 1 (временный)'), search, 'Gemini 4 Hydrogen', 'medium', 'antigravity'),
    person(L('LinkedIn Researcher 2 (temp)', 'Исследователь LinkedIn 2 (временный)'), search, 'Gemini 4 Hydrogen', 'medium', 'antigravity'),
  ];
  const many = (count: number, name: string, role: string | null, model: string, effort: string, provider: Who['provider'], busy: number[] = []) =>
    Array.from({ length: count }, (_, i) => person(`${name} ${i + 1}`, role, model, effort, provider, busy.includes(i) ? 2201 + i : undefined, 6 + i * 4));
  const development = L('Development', 'Разработка');
  const marketingName = L('Marketing', 'Маркетинг');
  const seven: Group[] = [{ dept: null, people: [orch] }, { dept: development, people: [head] }, { dept: marketingName, people: marketing }];
  const thirty: Group[] = [
    seven[0]!,
    { dept: development, people: [head, ...many(8, L('Developer', 'Разработчик'), L('Software developer', 'Программист'), 'Sonnet', 'medium', 'claude', [0, 1, 4]), person(L('Code reviewer', 'Проверяющий кода'), null, 'Opus', 'high', 'claude', 2209, 9)] },
    { dept: L('Design', 'Дизайн'), people: [person(L('Head of design', 'Руководитель дизайна'), null, 'Opus', 'high', 'claude'), ...many(4, L('UI designer', 'Дизайнер интерфейсов'), L('Product UI designer', 'Дизайнер продукта'), 'Sonnet', 'high', 'claude', [2])] },
    { dept: marketingName, people: [...marketing, ...many(3, L('Copywriter', 'Копирайтер'), copy, 'Gemini 4 Carbon', 'high', 'antigravity')] },
    { dept: L('Support', 'Поддержка'), people: many(6, L('Support agent', 'Агент поддержки'), L('Support specialist', 'Специалист поддержки'), 'Gemini 4 Hydrogen', 'medium', 'antigravity', [3]) },
  ];
  const one: Group[] = [{ dept: development, people: [person(L('Developer 1', 'Разработчик 1'), L('Backend developer', 'Разработчик сервера'), 'Sonnet', 'medium', 'claude', 2195, 22)] }];
  const plan: Group[] = [
    { dept: null, people: [orch] },
    { dept: development, people: [
      person(L('Developer 1', 'Разработчик 1'), L('Backend developer', 'Разработчик сервера'), 'Sonnet', 'medium', 'claude', 2195, 22),
      head,
      person(L('Developer 2', 'Разработчик 2'), L('Web developer', 'Веб-разработчик'), 'Sonnet', 'medium', 'claude'),
      person(L('Reviewer', 'Проверяющий'), L('Code reviewer', 'Проверяющий кода'), 'Opus', 'high', 'claude'),
      person(L('Tester', 'Тестировщик'), L('Quality engineer', 'Инженер по качеству'), 'Sonnet', 'medium', 'claude'),
    ] },
  ];
  return { seven, thirty, one, plan };
}

function agents(groups: Group[]): RunningAgent[] {
  return groups.flatMap(group => group.people.map(p => {
    const id = `a-${group.dept ?? 'company'}-${p.name}`;
    return {
      id, canOpen: true, name: p.name, busy: p.task !== undefined, title: p.role ? { en: p.role, ru: p.role } : null,
      department: group.dept ? { id: group.dept, name: group.dept } : null, provider: p.provider, modelName: p.model, effort: p.effort,
      since: p.task !== undefined ? ago(p.minutes!) : null, task: typeof p.task === 'number' ? { number: p.task, title: `#${p.task}` } : null, withCeo: p.task === 'you',
    };
  }));
}

function disk(low: boolean): DiskReport {
  return {
    total: gb(485.3), free: gb(low ? 4.1 : 66.4), threshold: gb(24),
    parts: { volumes: gb(41.8), images: gb(36.2), workingCopies: gb(14.6), buildCache: gb(11.3), containers: gb(2.4), recordings: 0, checkTemp: 0 },
    low: low ? { since: '2026-11-30T11:05:00.000Z' } : null, cleaned: [], copies: [], kept: [],
  } as unknown as DiskReport;
}

function machine(lang: Lang, state: string): MachineView {
  const offline = state === 'offline';
  const problem = state === 'problem';
  const data = company(lang);
  const groups = state === 'thirty' ? data.thirty : state === 'one' ? data.one : state === 'zero' || offline ? [] : data.seven;
  const parts = state === 'thirty' ? [{ run: 871, kind: 'tests' as const, task: 2201, part: 1, parts: 2, agent: lang === 'ru' ? 'Разработчик 1' : 'Developer 1', startedAt: ago(6) }] : [];
  return {
    id: 'm1', hostname: 'studio-pc', os: 'linux', arch: 'x64', owner: OWNER, online: !offline, programsOnline: !offline, lastSeenAt: offline ? ago(180) : null,
    plans: [{ id: 's-claude', provider: 'claude', status: 'ready', online: !offline }, { id: 's-agy', provider: 'antigravity', status: 'ready', online: !offline }],
    load: offline ? null : { cpus: 16, load: 1, memFree: 7.3 * GIB, memTotal: 15.3 * GIB, jobs: 0, tests: 0, cpuModel: 'AMD Ryzen 9 7950X', diskFree: gb(problem ? 4.1 : 66.4), diskTotal: gb(485.3), disk: disk(problem) },
    folders: [{ plan: 's-claude', bytes: gb(14.6) }],
    lendsTests: true, running: { agents: agents(groups), parts },
    silentSince: state === 'silent' ? ago(6 * 24 * 60) : null,
    programs: [{ id: 'claude', version: '2.1.332', updating: false, failed: false }, { id: 'codex', version: '0.172.0', updating: false, failed: false }, { id: 'kimi', version: '1.9.4', updating: false, failed: false }],
    otherBuild: problem ? { server: '9c9eab5d41', nodes: ['3f2a1b9c07'] } : null,
    core: { webPort: 4600, path: 'direct' }, keepsBackups: true, heldBackups: 3,
    fileStore: { id: 'm1', limitBytes: null, areaBytes: 10 * GIB, usedBytes: 1.2 * GIB, diskFree: offline ? null : gb(66.4) },
    access: {
      machine: { id: 'm1', networkId: 'n-studio', name: 'studio-pc', hostname: 'studio-pc', personId: 'p1', role: 'worker', os: 'linux', data: true },
      reachable: !offline, open: true, scope: 'orchestrator', employees: [], canOpen: true, canClose: true,
    },
    data: { number: 2, why: 'mostly.many_cores', pin: null, unfit: null, copy: { line: 'ready' }, leftAt: null },
  } as MachineView;
}

/* Seven drops, the newest first; while the machine is offline the newest has not ended. */
function history(offline: boolean): ConnectionHistory {
  const drops: [number, number, string][] = [[826, 2, 'server_stopped'], [1618, 41, 'missed_pongs'], [2480, 1, 'network'], [3900, 3, 'network'], [5400, 1, 'server_stopped'], [7000, 5, 'network'], [9000, 1, 'network']];
  return {
    summary: { drops: 7, averageMs: 8 * 60_000, cause: 'network' },
    events: drops.map(([from, long, cause], i) => {
      const open = offline && i === 0;
      const at = ago(from);
      const back = open ? null : ago(from - long);
      const offlineMs = open ? null : long * 60_000;
      return { at, back, offlineMs, cause, drops: [{ nodeId: 'n1', subscriptionId: 's-claude', at, back, offlineMs, cause, closeCode: 1006, closeReason: null, error: null, report: null }] };
    }),
  } as unknown as ConnectionHistory;
}

const sum = (total: number): TokenSum => ({ input: total * 0.15, output: total * 0.05, cacheRead: total * 0.75, cacheWrite: total * 0.05, total, turns: 12, noData: 0 });
const TOKENS: TokenPeriods = { today: sum(1_200_000), week: sum(8_400_000), month: sum(31_000_000), all: sum(96_000_000) };

function plans(lang: Lang, state: string): SubView[] {
  const full = state === 'limit';
  const login = state === 'login';
  const base = {
    kind: 'personal' as const, status: 'ready' as const, online: true, last4: null, owner: OWNER, place: COMPANY, budget: null, turnLimit: 4,
    isOrchestrator: false, accountsDiffer: false, signedInOnce: true, leaseMachine: null, agents: [] as RunningAgent[],
  };
  const windows = (five: number, week: number, rejected = false) => ({
    status: rejected ? 'rejected' as const : 'allowed' as const, complete: true,
    windows: [{ name: 'five_hour', utilization: five, resetsAt: ahead(rejected ? 38 : 130) }, { name: 'seven_day', utilization: week, resetsAt: ahead(4 * 24 * 60 + 5) }],
  });
  const claude: SubView = {
    ...base, id: 's-claude', provider: 'claude', label: 'Claude', tier: 'max', status: login ? 'needs_login' : 'ready',
    machines: [
      { id: 'm1', hostname: 'studio-pc', status: 'ready', online: true },
      { id: 'm2', hostname: 'mac-mini', status: login ? 'needs_login' : 'ready', online: login, hostOnline: login, hostLastSeenAt: ago(826) },
    ],
    accounts: [{ nodeId: 'n1', hostname: 'studio-pc', tier: 'max', email: 'ivan@example.com' }] as SubView['accounts'],
    limits: windows(full ? 1 : 0.42, full ? 0.63 : 0.18, full), limitsUpdatedAt: login ? ago(180) : ago(2),
    models: [{ id: 'opus', name: 'Opus' }, { id: 'sonnet', name: 'Sonnet' }], tokens: TOKENS,
    agents: agents(company(lang).plan),
    fallbacks: [{ subscription: 's-codex', model: null }, { subscription: 's-agy', model: null }],
  };
  const other = (id: string, provider: SubView['provider'], label: string, tier: string, five: number, week: number): SubView => ({
    ...base, id, provider, label, tier, machines: [{ id: 'm1', hostname: 'studio-pc', status: 'ready', online: true }], accounts: [], limits: windows(five, week), limitsUpdatedAt: ago(2), models: [], fallbacks: [],
  });
  return [claude, other('s-codex', 'codex', 'Codex', 'plus', 0.2, 0.1), other('s-agy', 'antigravity', 'Antigravity', 'ultra', 0.11, 0.07)];
}

async function opened(page: Page, shot: Shot): Promise<Locator> {
  const t = messages[shot.lang];
  const phone = shot.width <= 760;
  await page.setViewportSize({ width: shot.width, height: phone ? 760 : 900 });
  await page.clock.install({ time: NOW });
  await serveApi(page);
  await serveOwnerKey(page);
  await page.addInitScript(lang => { localStorage.setItem('hh-lang', lang); localStorage.setItem('hh-theme', 'cyberpunk'); }, shot.lang);
  const org: Org = { company: { id: 'c1', name: 'Acme' }, orchestrator: null, agents: { total: 0, working: 0 }, people: [], departments: [] };
  const only = (pathname: RegExp) => (url: URL) => pathname.test(url.pathname);
  const state = shot.state;
  await page.route(only(/^\/api\/org$/), route => route.fulfill({ json: org }));
  await page.route(only(/^\/api\/machines$/), route => route.fulfill({ json: { machines: [machine(shot.lang, state)], builtin: null, priority: true, move: null, canMove: true, copies: { leader: 'rack-01', copies: [{ hostname: 'studio-pc', sync: true }], onlySince: null } } }));
  await page.route(only(/^\/api\/machines\/m1\/connections$/), route => route.fulfill({ json: history(state === 'offline') }));
  await page.route(only(/^\/api\/machines\/access$/), route => route.fulfill({ json: { views: [] } }));
  await page.route(only(/^\/api\/nodes\/commands$/), route => route.fulfill({ json: { commands: [] } }));
  await page.route(only(/^\/api\/subscriptions$/), route => route.fulfill({ json: { subscriptions: plans(shot.lang, state) } }));
  await page.route(only(/^\/api\/subscriptions\/[^/]+\/tokens$/), route => route.fulfill({ json: { tokens: TOKENS, models: [{ model: 'opus', total: 22_000_000 }, { model: 'sonnet', total: 9_000_000 }] } }));
  await page.goto('/');
  const section = shot.card === 'machine' ? t.shell.tabs.machines : t.shell.tabs.subscriptions;
  await page.getByRole('navigation').getByRole('button', { name: section, exact: true }).click();
  const named = shot.card === 'machine' ? 'studio-pc' : 'Claude';
  await page.getByRole('button', { name: t.tables.openCard(named), exact: true }).click();
  const card = page.getByRole('article', { name: shot.card === 'machine' ? 'studio-pc' : 'Claude, Ivan Korol', exact: true });
  await expect(card).toBeVisible();
  const key = ({ people: 'employees', link: 'connections' } as Record<string, string>)[shot.tab] ?? shot.tab;
  await card.getByRole('tab', { name: new RegExp(`^${(t.cards.tabs as unknown as Record<string, string>)[key]!}`) }).click();
  /* What the tab loads has come. */
  await expect(card.locator('[role="tabpanel"] [aria-busy="true"], [role="tabpanel"] .spin')).toHaveCount(0);
  if (shot.card === 'machine' && shot.tab === 'link') await expect(card.locator('.mc-drops > li').first()).toBeVisible();
  if (shot.tab === 'usage') await expect(card.locator('.tk-sum')).toHaveCount(4);
  await page.evaluate(async () => { await document.fonts.ready; });
  await page.mouse.move(0, 0);
  return card;
}

/* What of the card lies outside it or is cut, and each word that leaves the frame it belongs to: its block, an
   employee's tile, an empty block, the head or its tab. */
async function broken(card: Locator): Promise<string[]> {
  return card.evaluate(root => {
    const out: string[] = [];
    const frame = root.getBoundingClientRect();
    const name = (el: Element) => `${el.tagName.toLowerCase()}.${el.getAttribute('class') ?? ''} "${(el.textContent ?? '').trim().slice(0, 40)}"`;
    const hidden = (el: Element) => Boolean(el.closest('svg, .sr, option, select'));
    for (const el of root.querySelectorAll('*')) {
      const box = el.getBoundingClientRect();
      if (!box.width || !box.height || hidden(el)) continue;
      if (box.left < frame.left - 1 || box.right > frame.right + 1) out.push(`outside the card: ${name(el)} ${Math.round(box.left)}..${Math.round(box.right)} of ${Math.round(frame.left)}..${Math.round(frame.right)}`);
      const css = getComputedStyle(el);
      if (css.textOverflow === 'ellipsis') out.push(`ends in dots: ${name(el)}`);
      if (css.display !== 'inline' && el.scrollWidth > el.clientWidth + 1 && css.overflowX !== 'visible') out.push(`cut: ${name(el)} ${el.scrollWidth} in ${el.clientWidth}`);
    }
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const el = node.parentElement!;
      if (!node.textContent!.trim() || hidden(el)) continue;
      const home = el.closest('.cb-block, .emp-tile, .cb-empty, .cv-head, [role="tab"]') ?? root;
      const own = home.getBoundingClientRect();
      range.selectNodeContents(node);
      for (const r of range.getClientRects()) {
        if (r.width && (r.left < own.left - 1 || r.right > own.right + 1 || r.top < own.top - 2 || r.bottom > own.bottom + 2))
          out.push(`word out of its frame: "${node.textContent!.trim().slice(0, 40)}" of ${name(home)}`);
      }
    }
    if (document.documentElement.scrollWidth > innerWidth) out.push(`the page is ${document.documentElement.scrollWidth}px wide in ${innerWidth}`);
    return out;
  });
}

function shotPath(info: TestInfo, file: string): string {
  if (!SHOTS) return info.outputPath(file);
  mkdirSync(SHOTS, { recursive: true });
  return `${SHOTS}/${file}`;
}

/* The card in a window as tall as it needs, so none of it scrolls away. */
async function shoot(page: Page, piece: Locator, path: string): Promise<void> {
  const size = page.viewportSize()!;
  const tall = await page.evaluate(() => Math.max(innerHeight, ...[...document.querySelectorAll('*')].map(el => el.getBoundingClientRect().top + el.scrollHeight)));
  await page.setViewportSize({ width: size.width, height: Math.min(8000, Math.ceil(tall)) });
  await piece.scrollIntoViewIfNeeded();
  await piece.screenshot({ path });
  await page.setViewportSize(size);
}

for (const shot of shots()) {
  test(`the card as the mockup draws it: ${nameOf(shot)}`, async ({ page }, info) => {
    const errors: string[] = [];
    page.on('pageerror', error => errors.push(error.message));
    const card = await opened(page, shot);
    await shoot(page, card, shotPath(info, `${nameOf(shot)}.png`));
    expect(await broken(card)).toEqual([]);
    expect(errors).toEqual([]);
  });
}

/* The mark of a machine whose reports stopped stands in the new head, which the mockup does not draw. */
for (const [lang, width] of [['en', 1440], ['ru', 375]] as const) {
  test(`the head of a machine whose reports stopped, ${lang} ${width}`, async ({ page }, info) => {
    const card = await opened(page, { card: 'machine', tab: 'people', state: 'silent', lang, width });
    const since = new Intl.RelativeTimeFormat(lang, { numeric: 'auto' }).format(-6, 'day');
    await expect(card.locator('.cv-head').getByText(messages[lang].machines.noReport(since), { exact: true })).toBeVisible();
    expect(await broken(card)).toEqual([]);
    await shoot(page, card, shotPath(info, `machine-people-silent-${lang}-${width}.png`));
  });
}

/* The tabs as the pointer and the keyboard leave them. */
test('the card tabs under the pointer and the keyboard', async ({ page, browserName }, info) => {
  const card = await opened(page, { card: 'plan', tab: 'people', state: 'ok', lang: 'en', width: 1440 });
  const list = card.getByRole('tablist');
  await card.getByRole('tab', { name: new RegExp(`^${en.cards.tabs.machines}`) }).hover();
  await list.screenshot({ path: shotPath(info, `tabs-hover-${browserName}.png`) });
  await page.mouse.move(0, 0);
  await card.getByRole('tab', { selected: true }).focus();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Tab');
  await list.screenshot({ path: shotPath(info, `tabs-focus-chosen-${browserName}.png`) });
  await page.keyboard.press('ArrowRight');
  await list.screenshot({ path: shotPath(info, `tabs-focus-other-${browserName}.png`) });
});

/* The turn limit with its error, in the focus and out of it, and once typed again (#53). */
for (const [lang, width] of [['en', 1440], ['ru', 375]] as const) {
  test(`the turn limit's error and its focus, ${lang} ${width}`, async ({ page }, info) => {
    const t = messages[lang];
    const card = await opened(page, { card: 'plan', tab: 'settings', state: 'ok', lang, width });
    const tasks = card.getByRole('region', { name: t.shell.tabs.tasks, exact: true });
    const input = tasks.getByRole('spinbutton', { name: t.subs.turnLimit });
    await input.fill('6');
    await tasks.getByRole('button', { name: t.common.save, exact: true }).click();
    await expect(input).toBeFocused();
    await expect(input).toHaveAttribute('aria-invalid', 'true');
    await expect(tasks.getByText(t.subs.turnLimitProblem, { exact: true })).toBeVisible();
    expect(await broken(card)).toEqual([]);
    await tasks.scrollIntoViewIfNeeded();
    await tasks.screenshot({ path: shotPath(info, `plan-settings-turns-error-focus-${lang}-${width}.png`) });
    await input.blur();
    await tasks.screenshot({ path: shotPath(info, `plan-settings-turns-error-${lang}-${width}.png`) });
    await input.fill('5');
    await expect(input).not.toHaveAttribute('aria-invalid', 'true');
    await tasks.screenshot({ path: shotPath(info, `plan-settings-turns-typed-${lang}-${width}.png`) });
  });
}
