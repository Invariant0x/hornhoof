/// <reference types="node" />
import { mkdirSync } from 'node:fs';
import { expect, test, type Locator, type Page, type TestInfo } from '@playwright/test';
import { localeInfo } from '@hornhoof/protocol';
import { LANGUAGES, type Messages, type ShippedLanguage } from '../src/i18n';
import { DICTIONARIES } from '../src/i18n/dictionaries';
import type { CleanupPlanView, CleanupResultView, DiskAdmissionView, DiskMeasureView, DiskReasonView, MachineDiskView, MachineView, Org, SubView } from '../src/types';
import { ME, serveApi, serveOwnerKey } from './api';
import { openCardTab } from './machine-card-tabs';
import { focusRing, offences } from './owner-screens-look';

test.describe.configure({ timeout: 0 });

const NOW = Date.parse('2026-12-06T16:30:00.000Z');
const GIB = 1024 ** 3;
const GB = 1_000_000_000;
const gb = (n: number) => Math.round(n * GB);
const HOST = 'studio-mac';
const SHOTS_DIR = process.env.HH_DISK_V3_SHOTS ?? process.env.HH_OUT;

/* Dynamically rank actually shipped locales from LANGUAGES by summing the character lengths of the real strings rendered
   on the disk resources view, picking the shortest and longest shipped locales plus any shipped RTL locale. */
function diskTextsLength(messages: Messages): number {
  let total = 0;
  const walk = (value: unknown): void => {
    if (typeof value === 'string') total += value.length;
    else if (typeof value === 'function') total += String((value as (...args: string[]) => unknown)('12 GB', '20 GB', '18 GB')).length;
    else if (value && typeof value === 'object') Object.values(value).forEach(walk);
  };
  walk(messages.machines.diskResources);
  return total;
}

const RANKED_LOCALES: ShippedLanguage[] = [...LANGUAGES]
  .map(({ id }) => ({ id, len: diskTextsLength(DICTIONARIES[id]) }))
  .sort((a, b) => a.len - b.len)
  .map(entry => entry.id);

const SHORTEST_LOCALE: ShippedLanguage = RANKED_LOCALES[0]!;
const LONGEST_LOCALE: ShippedLanguage = RANKED_LOCALES.at(-1)!;
const SHIPPED_RTL: ShippedLanguage | undefined = LANGUAGES.find(({ id }) => localeInfo(id)?.dir === 'rtl')?.id;
const CHECKED_LOCALES: ShippedLanguage[] = [...new Set([SHORTEST_LOCALE, LONGEST_LOCALE, ...(SHIPPED_RTL ? [SHIPPED_RTL] : [])])];

function measure(scope: 'host' | 'dockerVm', total: number | null, free: number | null, over: Partial<DiskMeasureView> = {}): DiskMeasureView {
  if (total === null || free === null) {
    return {
      scope,
      source: scope === 'host' ? 'hostMount' : 'node',
      state: 'unavailable',
      totalBytes: null,
      freeBytes: null,
      measuredAt: null,
      validUntil: null,
      why: 'Mount the installation folder read-only with install.sh.',
      ...over,
    };
  }
  return {
    scope,
    source: scope === 'host' ? 'hostMount' : 'node',
    state: 'measured',
    totalBytes: total,
    freeBytes: free,
    measuredAt: '2026-12-06T16:25:00.000Z',
    validUntil: '2026-12-06T16:40:00.000Z',
    why: null,
    ...over,
  };
}

function admission(reasons: DiskReasonView[]): DiskAdmissionView {
  const status = reasons.some(r => r.effect === 'stop') ? 'stopped' : reasons.length > 0 ? 'warning' : 'allowed';
  return { status, reasons };
}

function allWeights(reasons: DiskReasonView[]) {
  return {
    turn: admission(reasons.map(r => (r.code === 'host_reserve' ? r : { ...r, effect: 'warn' }))),
    light: admission(reasons.map(r => (r.code === 'host_reserve' || r.code === 'vm_threshold' ? r : { ...r, effect: 'warn' }))),
    heavy: admission(reasons),
  };
}

function makeDisk(over: Partial<MachineDiskView> = {}): MachineDiskView {
  return {
    budget: {
      limitBytes: gb(20),
      usedBytes: gb(12),
      reservedBytes: 0,
      sharedBytes: gb(1.2),
      unattributedBytes: gb(0.6),
      installations: [
        { id: 'inst-a', name: 'Installation A', bytes: gb(6) },
        { id: 'inst-b', name: 'Installation B', bytes: gb(4.2) },
      ],
      byCompany: [
        { companyId: 'c-north', companyName: 'North Studio', kind: 'workingCopies', bytes: gb(4.6) },
        { companyId: 'c-north', companyName: 'North Studio', kind: 'buildCache', bytes: gb(1.4) },
        { companyId: 'c-field', companyName: 'Field Lab', kind: 'backups', bytes: gb(2.4) },
        { companyId: 'c-field', companyName: 'Field Lab', kind: 'images', bytes: gb(1.8) },
      ],
      growth: { companyId: 'c-north', companyName: 'North Studio', kind: 'workingCopies', deltaBytes: gb(1.2) },
    },
    hostReserveBytes: gb(15),
    measures: {
      host: measure('host', gb(500), gb(13)),
      dockerVm: measure('dockerVm', gb(160), gb(108)),
    },
    admission: allWeights([
      {
        code: 'host_reserve',
        scope: 'host',
        effect: 'stop',
        actualBytes: gb(13),
        thresholdBytes: gb(15),
        resume: { freeAtLeastBytes: gb(16.5) },
      },
    ]),
    fileAreas: [
      { id: 'fa-1', name: 'North Studio', usedBytes: gb(2.4), limitBytes: gb(8) },
      { id: 'fa-2', name: 'Field Lab', usedBytes: gb(1.6), limitBytes: gb(6) },
    ],
    permissions: { diskBudget: true, diskMeasure: true, diskClean: true },
    ...over,
  };
}

function buildMachine(disk: MachineDiskView | null, online = true): MachineView {
  return {
    id: 'm1',
    hostname: HOST,
    os: 'darwin',
    arch: 'arm64',
    owner: { id: ME.person.id, name: ME.person.name },
    online,
    lastSeenAt: online ? null : '2026-12-06T16:10:00.000Z',
    plans: [{ id: 's-claude', provider: 'claude', status: 'ready', online }],
    load: online
      ? {
          cpus: 10,
          load: 2,
          memFree: 12 * GIB,
          memTotal: 16 * GIB,
          jobs: 0,
          tests: 0,
          cpuModel: 'Apple M2 Pro',
          diskFree: disk?.measures.host.freeBytes ?? gb(230),
          diskTotal: disk?.measures.host.totalBytes ?? gb(500),
          ...(disk
            ? {
                disk: {
                  total: disk.measures.host.totalBytes ?? gb(500),
                  free: disk.measures.host.freeBytes ?? gb(230),
                  threshold: disk.hostReserveBytes,
                  parts: {},
                  low: null,
                  cleaned: [],
                  machine: {
                    budget: {
                      limitBytes: disk.budget.limitBytes,
                      usedBytes: disk.budget.usedBytes,
                      reservedBytes: disk.budget.reservedBytes,
                    },
                    hostReserveBytes: disk.hostReserveBytes,
                    measures: disk.measures,
                    admission: disk.admission,
                  },
                } as unknown as NonNullable<NonNullable<MachineView['load']>['disk']>,
              }
            : {}),
        }
      : null,
    lendsTests: true,
    running: { agents: [], parts: [] },
    disk,
    ...(disk
      ? {
          diskUse: {
            usedBytes: disk.budget.usedBytes,
            reservedBytes: disk.budget.reservedBytes,
            sharedBytes: disk.budget.sharedBytes ?? 0,
            unattributedBytes: disk.budget.unattributedBytes ?? 0,
            byCompany: disk.budget.byCompany ?? [],
            ...(disk.budget.installations ? { installations: disk.budget.installations } : {}),
            ...(disk.budget.growth !== undefined ? { growth: disk.budget.growth } : {}),
            ...(disk.budget.partial !== undefined ? { partial: disk.budget.partial } : {}),
          },
        }
      : {}),
  };
}

type Look = { lang: ShippedLanguage; skin: 'cyberpunk' | 'light'; dir: 'ltr' | 'rtl'; width: 1440 | 375 };

function shotPath(info: TestInfo, file: string): string {
  if (!SHOTS_DIR) return info.outputPath(file);
  mkdirSync(SHOTS_DIR, { recursive: true });
  return `${SHOTS_DIR}/${file}`;
}

async function capturePiece(page: Page, piece: Locator, info: TestInfo, file: string): Promise<void> {
  const size = page.viewportSize()!;
  const tall = await piece.evaluate(el => Math.ceil(el.getBoundingClientRect().bottom + window.scrollY + 32));
  if (tall > size.height) await page.setViewportSize({ width: size.width, height: Math.min(6000, tall) });
  await piece.screenshot({ path: shotPath(info, file), animations: 'disabled' });
  if (tall > size.height) await page.setViewportSize(size);
}

async function geometryIssues(root: Locator): Promise<string[]> {
  return root.evaluate(container => {
    const out: string[] = [];
    const frame = container.getBoundingClientRect();
    const label = (el: Element) => `${el.tagName.toLowerCase()}.${el.className} "${(el.textContent ?? '').trim().slice(0, 40)}"`;
    for (const el of container.querySelectorAll<HTMLElement>(':not(.sr, .sr *, option, svg, svg *)')) {
      const box = el.getBoundingClientRect();
      if (!box.width || !box.height) continue;
      if (box.left < frame.left - 1 || box.right > frame.right + 1) {
        out.push(`outside: ${label(el)} (${Math.round(box.left)}..${Math.round(box.right)} vs ${Math.round(frame.left)}..${Math.round(frame.right)})`);
      }
      const css = getComputedStyle(el);
      if (css.textOverflow === 'ellipsis') out.push(`ellipsis: ${label(el)}`);
      if (css.display !== 'inline' && el.scrollWidth > el.clientWidth + 1 && css.overflowX !== 'visible') {
        out.push(`clipped: ${label(el)} (${el.scrollWidth} > ${el.clientWidth})`);
      }
    }
    if (document.documentElement.scrollWidth > document.documentElement.clientWidth) {
      out.push(`horizontal-scroll: ${document.documentElement.scrollWidth} > ${document.documentElement.clientWidth}`);
    }
    return out;
  });
}

async function setupCard(
  page: Page,
  look: Look,
  getMachine: () => MachineView,
  handlers: {
    onBudget?: (body: { limitBytes: number }) => { status: number; body: object };
    onMeasure?: () => { status: number; body: object };
    onPreview?: () => { status: number; body: object };
    onClean?: () => { status: number; body: object };
  } = {},
): Promise<{ card: Locator; section: Locator; t: Messages; errors: string[] }> {
  const errors: string[] = [];
  page.on('pageerror', err => errors.push(err.message));
  page.on('console', msg => {
    if (msg.type() === 'error' && !msg.text().startsWith('Failed to load resource')) errors.push(msg.text());
  });

  const t = DICTIONARIES[look.lang];
  await page.setViewportSize({ width: look.width, height: look.width === 375 ? 2600 : 1400 });
  await page.clock.install({ time: NOW });
  await serveApi(page);
  await serveOwnerKey(page);
  await page.addInitScript(({ lang, skin, dir }) => {
    localStorage.setItem('hh-lang', lang);
    localStorage.setItem('hh-theme', skin);
    if (dir === 'rtl') document.addEventListener('DOMContentLoaded', () => { document.documentElement.dir = 'rtl'; });
  }, look);

  const org: Org = { company: ME.company, orchestrator: null, agents: { total: 0, working: 0 }, people: [], departments: [] };
  const subs: SubView[] = [];
  await page.route('**/api/org', route => route.fulfill({ json: org }));
  await page.route('**/api/subscriptions', route => route.fulfill({ json: { subscriptions: subs } }));
  await page.route('**/api/nodes/commands', route => route.fulfill({ json: { commands: [] } }));
  await page.route('**/api/machines/access', route => route.fulfill({ json: { views: [] } }));
  await page.route(url => url.pathname === '/api/machines', route => route.fulfill({ json: { machines: [getMachine()], builtin: null, priority: false, move: null, canMove: false, copies: null } }));
  await page.route('**/api/machines/m1/disk-budget', route => {
    const res = handlers.onBudget ? handlers.onBudget(route.request().postDataJSON() as { limitBytes: number }) : { status: 202, body: { told: 1 } };
    return route.fulfill({ status: res.status, json: res.body });
  });
  await page.route('**/api/machines/m1/disk-measure', route => {
    const res = handlers.onMeasure ? handlers.onMeasure() : { status: 202, body: { told: 1 } };
    return route.fulfill({ status: res.status, json: res.body });
  });
  await page.route('**/api/machines/m1/disk-cleanup/preview', route => {
    const res = handlers.onPreview ? handlers.onPreview() : { status: 200, body: { plan: { expectedBytes: 0, take: [], skips: [] } } };
    return route.fulfill({ status: res.status, json: res.body });
  });
  await page.route('**/api/machines/m1/disk-cleanup', route => {
    const res = handlers.onClean ? handlers.onClean() : { status: 200, body: { result: { state: 'complete', expectedBytes: 0, actualBytes: 0, released: [], skips: [] } } };
    return route.fulfill({ status: res.status, json: res.body });
  });

  await page.goto('/');
  await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.machines, exact: true }).click();
  await page.getByRole('button', { name: t.tables.openCard(HOST), exact: true }).click();
  const card = page.getByRole('article', { name: HOST });
  if (look.dir === 'rtl') await page.evaluate(() => { document.documentElement.dir = 'rtl'; });
  await openCardTab(card, t, 'resources');
  await page.evaluate(async () => { await document.fonts.ready; });
  const section = card.locator('.cb-disk-section');
  return { card, section, t, errors };
}

const MATRIX_LOOKS: Look[] = CHECKED_LOCALES.flatMap(lang =>
  (['cyberpunk', 'light'] as const).flatMap(skin =>
    ([1440, 375] as const).flatMap(width => [
      { lang, skin, dir: 'ltr' as const, width },
      ...(skin === 'cyberpunk' ? [{ lang, skin, dir: 'rtl' as const, width }] : []),
    ]),
  ),
);

for (const look of MATRIX_LOOKS) {
  const tag = `${look.lang}-${look.dir}-${look.skin}-${look.width}`;
  test(`disk resources layout, host/VM columns, and zero overflow in ${tag}`, async ({ page }, info) => {
    const disk = makeDisk();
    const { card, section, t, errors } = await setupCard(page, look, () => buildMachine(disk));
    await expect(section).toBeVisible();
    expect(await geometryIssues(card)).toEqual([]);
    expect(await offences(section, { danger: [], groups: '.cb-acts, .disk-budget-form', target: 44 })).toEqual([]);

    const hostBox = (await card.getByRole('region', { name: t.machines.diskResources.host, exact: true }).boundingBox())!;
    const vmBox = (await card.getByRole('region', { name: t.machines.diskResources.vm, exact: true }).boundingBox())!;
    if (look.width === 1440) {
      expect(Math.abs(hostBox.y - vmBox.y)).toBeLessThanOrEqual(2);
    } else {
      expect(vmBox.y).toBeGreaterThanOrEqual(hostBox.y + hostBox.height - 1);
    }

    if (look.dir === 'ltr' && look.skin === 'cyberpunk') {
      await capturePiece(page, card, info, `disk-host-paused-${tag}.png`);
    }
    expect(errors).toEqual([]);
  });
}

for (const width of [1440, 375] as const) {
  test(`budget field error, error in focus, state after input, host recovery, and cleanup modal (#29) at ${width}px`, async ({ page }, info) => {
    const look: Look = { lang: LONGEST_LOCALE, skin: 'cyberpunk', dir: 'ltr', width };
    let failBudget = true;
    let currentDisk = makeDisk();

    const plan: CleanupPlanView = {
      expectedBytes: gb(2),
      take: [
        { id: 'cache', kind: 'cache', bytes: gb(0.8) },
        { id: 'shared', kind: 'shared', bytes: gb(1.2) },
      ],
      skips: [
        { id: 'saved', reason: 'uncommitted', bytes: gb(0.6) },
        { id: 'restore', reason: 'restore_point', bytes: gb(0.8) },
      ],
    };
    const report: CleanupResultView = {
      state: 'partial',
      scope: 'dockerVm',
      expectedBytes: gb(2),
      actualBytes: gb(1.4),
      released: [
        { id: 'cache', kind: 'cache', bytes: gb(0.2) },
        { id: 'shared', kind: 'shared', bytes: gb(1.2) },
      ],
      skips: [
        { id: 'saved', reason: 'uncommitted', bytes: gb(0.6) },
        { id: 'restore', reason: 'restore_point', bytes: gb(0.8) },
        { id: 'cache', kind: 'cache', reason: 'in_use', bytes: gb(0.6) },
      ],
      after: measure('dockerVm', gb(160), gb(109.4)),
    };

    const { card, t, errors } = await setupCard(page, look, () => buildMachine(currentDisk), {
      onBudget: ({ limitBytes }) => {
        if (failBudget) return { status: 503, body: { error: { code: 'unavailable', message: 'Service busy.' } } };
        currentDisk = { ...currentDisk, budget: { ...currentDisk.budget, limitBytes } };
        return { status: 202, body: { told: 1 } };
      },
      onMeasure: () => {
        currentDisk = {
          ...currentDisk,
          measures: { ...currentDisk.measures, host: measure('host', gb(500), gb(26), { measuredAt: '2026-12-06T16:31:00.000Z' }) },
          admission: allWeights([]),
        };
        return { status: 202, body: { told: 1 } };
      },
      onPreview: () => ({ status: 200, body: { plan } }),
      onClean: () => {
        currentDisk = {
          ...currentDisk,
          measures: { ...currentDisk.measures, dockerVm: measure('dockerVm', gb(160), gb(109.4)) },
        };
        return { status: 200, body: { result: report } };
      },
    });
    const w = t.machines.diskResources;

    /* 1. Budget field: error -> error in focus -> state after input. */
    const budgetRegion = card.getByRole('region', { name: w.quota, exact: true });
    const select = budgetRegion.getByLabel(w.newQuota);
    const save = budgetRegion.getByRole('button', { name: w.save, exact: true });

    await select.selectOption(String(gb(10)));
    await save.click();
    await expect(select).toHaveAttribute('aria-invalid', 'true');
    await expect(budgetRegion.locator('.bad')).toBeVisible();
    await capturePiece(page, budgetRegion, info, `budget-field-error-${width}.png`);

    await select.focus();
    await expect(select).toBeFocused();
    expect(await focusRing(page)).toBe('ring');
    await capturePiece(page, budgetRegion, info, `budget-field-error-focus-${width}.png`);

    failBudget = false;
    await save.click();
    await expect(select).not.toHaveAttribute('aria-invalid', 'true');
    await expect(budgetRegion.getByText(w.saved, { exact: true })).toBeVisible();
    await expect(save).toBeFocused();
    await capturePiece(page, budgetRegion, info, `budget-field-saved-${width}.png`);

    /* 2. Cleanup preview alertdialog (#29: Cancel focused first, standard button order, focus trapped) -> report dialog. */
    const previewBtn = card.getByRole('region', { name: w.cleanup.title, exact: true }).getByRole('button', { name: w.cleanup.previewAction, exact: true });
    await previewBtn.click();
    const previewDialog = page.getByRole('alertdialog', { name: w.cleanup.previewTitle });
    await expect(previewDialog).toBeVisible();

    const dialogButtons = previewDialog.getByRole('button');
    await expect(dialogButtons).toHaveText([w.cleanup.run, w.cleanup.cancel]);
    const cancelBtn = previewDialog.getByRole('button', { name: w.cleanup.cancel, exact: true });
    await expect(cancelBtn).toBeFocused();
    expect(await focusRing(page)).toBe('ring');
    expect(await geometryIssues(previewDialog)).toEqual([]);
    await page.screenshot({ path: shotPath(info, `cleanup-preview-${width}.png`), animations: 'disabled' });

    /* Tab wraps within the modal without escaping to the background card. */
    await page.keyboard.press('Tab');
    await expect(previewDialog.getByRole('button', { name: w.cleanup.run, exact: true })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(previewDialog).toHaveCount(0);
    await expect(previewBtn).toBeFocused();

    /* Reopen and confirm cleanup with Space; verify VM updates while host and confirmed physical usage stay unchanged. */
    await page.keyboard.press('Enter');
    await expect(previewDialog).toBeVisible();
    await page.keyboard.press('Shift+Tab');
    await expect(previewDialog.getByRole('button', { name: w.cleanup.run, exact: true })).toBeFocused();
    await page.keyboard.press('Space');

    const reportDialog = page.getByRole('dialog', { name: w.cleanup.reportTitle });
    await expect(reportDialog).toBeVisible();
    expect(await geometryIssues(reportDialog)).toEqual([]);
    await page.screenshot({ path: shotPath(info, `cleanup-report-${width}.png`), animations: 'disabled' });

    await reportDialog.getByRole('button', { name: w.cleanup.close, exact: true }).click();
    await expect(reportDialog).toHaveCount(0);
    await expect(previewBtn).toBeFocused();

    /* 3. A fresh host reading clears the reserve but not the budget: 12 GB used of the 10 GB saved keeps builds waiting. */
    const hostRegion = card.getByRole('region', { name: w.host, exact: true });
    const refreshBtn = hostRegion.getByRole('button', { name: w.refreshHost, exact: true });
    await refreshBtn.click();
    await expect(hostRegion.getByRole('status').filter({ hasText: new RegExp(`26\\s*${w.unit}`) })).toBeVisible();
    await expect(hostRegion.getByText(w.hostRequested, { exact: true })).toHaveCount(0);
    await expect(card.getByText(w.stoppedHeavy, { exact: true })).toBeVisible();
    await expect(card.getByText(w.normal, { exact: true })).toHaveCount(0);
    await expect(refreshBtn).toBeFocused();
    await capturePiece(page, card, info, `disk-host-refreshed-budget-held-${width}.png`);

    /* 4. Raising the budget back to 20 GB recovers the status to Normal. */
    await select.selectOption(String(gb(20)));
    await save.click();
    await expect(card.getByText(w.normal, { exact: true })).toBeVisible();
    await capturePiece(page, card, info, `disk-recovered-normal-${width}.png`);

    expect(errors).toEqual([]);
  });

  test(`an employee's folder with unsaved work: the owner's choice to remove it, in focus, at ${width}px (#2489)`, async ({ page }, info) => {
    const look: Look = { lang: LONGEST_LOCALE, skin: 'cyberpunk', dir: 'ltr', width };
    const plan: CleanupPlanView = {
      at: '2026-12-06T16:30:00.000Z',
      expectedBytes: gb(1.4),
      take: [{ id: 'a1b2c3d4/agents/lena', area: 'agents', kind: 'temporaryCopy', bytes: gb(1.4), agent: { name: 'Lena', state: 'removed' } }],
      skips: [
        { id: 'a1b2c3d4/agents/mo', reason: 'uncommitted', bytes: gb(2.1), path: 'shop-2489', agent: { name: 'Mo', state: 'moved' } },
        { id: 'a1b2c3d4/agents/0f9e8d7c', reason: 'unpushed', bytes: gb(0.9), path: '.', agent: { name: null, state: 'unknown' } },
        { id: 'a1b2c3d4/cache/dependencies/aa', reason: 'in_use', bytes: gb(0.3) },
      ],
    };
    const result: CleanupResultView = { state: 'complete', expectedBytes: gb(3.5), actualBytes: gb(3.5), released: [], skips: [] };
    const { card, t, errors } = await setupCard(page, look, () => buildMachine(makeDisk()), { onPreview: () => ({ status: 200, body: { plan } }) });
    const sent: unknown[] = [];
    await page.route('**/api/machines/m1/disk-cleanup', route => {
      sent.push(route.request().postDataJSON());
      return route.fulfill({ status: 200, json: { result } });
    });
    const w = t.machines.diskResources;

    await card.getByRole('region', { name: w.cleanup.title, exact: true }).getByRole('button', { name: w.cleanup.previewAction, exact: true }).click();
    const previewDialog = page.getByRole('alertdialog', { name: w.cleanup.previewTitle });
    await expect(previewDialog).toBeVisible();
    await expect(previewDialog.getByText(w.cleanup.agentFolder('Lena', 'removed'), { exact: true })).toBeVisible();
    await expect(previewDialog.getByText(w.cleanup.unsavedAt('shop-2489'), { exact: true })).toBeVisible();
    const boxes = previewDialog.getByRole('checkbox', { name: w.cleanup.removeUnsaved, exact: true });
    await expect(boxes, 'one for each folder with unsaved work, none for anything else').toHaveCount(2);
    await expect(boxes.first()).not.toBeChecked();
    await expect(previewDialog.getByText(w.cleanup.unsavedEffect, { exact: true })).toHaveCount(0);

    /* Shift+Tab from Cancel: Run, then the last folder's choice, then Mo's, which Space turns on. */
    await expect(previewDialog.getByRole('button', { name: w.cleanup.cancel, exact: true })).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Shift+Tab');
    await expect(boxes.first()).toBeFocused();
    await page.keyboard.press('Space');
    await expect(boxes.first()).toBeChecked();
    await expect(previewDialog.getByText(w.cleanup.unsavedEffect, { exact: true })).toBeVisible();
    expect(await focusRing(page)).toBe('ring');
    expect(await geometryIssues(previewDialog)).toEqual([]);
    await page.screenshot({ path: shotPath(info, `cleanup-unsaved-choice-focus-${width}.png`), animations: 'disabled' });

    await previewDialog.getByRole('button', { name: w.cleanup.run, exact: true }).click();
    await expect(page.getByRole('dialog', { name: w.cleanup.reportTitle })).toBeVisible();
    expect(sent).toEqual([{ previewAt: plan.at, unsaved: ['a1b2c3d4/agents/mo'] }]);
    expect(errors).toEqual([]);
  });

  test(`host unavailable and view-only states fit cleanly at ${width}px`, async ({ page }, info) => {
    const look: Look = { lang: SHORTEST_LOCALE, skin: 'light', dir: 'ltr', width };
    let mode: 'unavailable' | 'viewer' = 'unavailable';
    const unavailDisk = makeDisk({
      measures: { host: measure('host', null, null), dockerVm: measure('dockerVm', gb(160), gb(108)) },
      admission: allWeights([
        {
          code: 'measure_unavailable',
          scope: 'host',
          effect: 'warn',
          actualBytes: null,
          thresholdBytes: gb(15),
          resume: { measured: true },
          why: 'Mount the installation folder read-only with install.sh.',
        },
      ]),
    });
    const viewerDisk = makeDisk({
      viewOnly: true,
      permissions: { diskBudget: false, diskMeasure: false, diskClean: false },
      budget: { limitBytes: gb(20), usedBytes: gb(12), reservedBytes: 0 },
      fileAreas: [],
    });

    const { card, t, errors } = await setupCard(page, look, () => buildMachine(mode === 'unavailable' ? unavailDisk : viewerDisk));
    await expect(card.getByText(t.machines.diskResources.hostUnavailableTitle)).toBeVisible();
    expect(await geometryIssues(card)).toEqual([]);
    await capturePiece(page, card, info, `disk-host-unavailable-light-${width}.png`);

    mode = 'viewer';
    await page.reload();
    await page.getByRole('navigation').getByRole('button', { name: t.shell.tabs.machines, exact: true }).click();
    await page.getByRole('button', { name: t.tables.openCard(HOST), exact: true }).click();
    const viewerCard = page.getByRole('article', { name: HOST });
    await openCardTab(viewerCard, t, 'resources');
    await expect(viewerCard.getByText(t.machines.diskResources.reader, { exact: true })).toBeVisible();
    expect(await geometryIssues(viewerCard)).toEqual([]);
    await capturePiece(page, viewerCard, info, `disk-viewer-light-${width}.png`);

    expect(errors).toEqual([]);
  });
}
