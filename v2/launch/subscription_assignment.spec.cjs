const { test, expect } = require('./launch-fixture.cjs');

async function setupCompanyAndPlans(request, companyURL) {
  const createRes = await request.post(companyURL + 'api/company', {
    data: { name: 'QA', world: 'cyberpunk', template: 'startup' },
  });
  expect(createRes.ok()).toBeTruthy();

  const plansRes = await request.get(companyURL + 'api/plans');
  expect(plansRes.ok()).toBeTruthy();
  return plansRes.json();
}

test('assign local_model to orchestrator with retry on 409', async ({ page, request, companyURL }) => {
  const basePlans = await setupCompanyAndPlans(request, companyURL);

  const plansData = {
    ...basePlans,
    connected: ['local_model', 'custom_api'],
    ready: ['local_model', 'custom_api'],
  };

  let putCount = 0;
  let summaryCount = 0;

  await page.route('**/api/plans', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(plansData) })
  );

  await page.route('**/api/team/connections', (route) => {
    summaryCount++;
    if (summaryCount === 1) {
      return route.fulfill({ status: 503, body: '' });
    }
    const provider = putCount === 0 ? 'custom_api' : putCount === 1 ? null : 'local_model';
    const connectionsData = {
      owner: 'owner',
      host: 'host',
      assignments: provider ? { [provider]: [{ id: 'orchestrator', name: 'Orchestrator' }] } : {},
      endpointChoices: { local_model: { model: 'model-for-review', version: 'v-local' } },
    };
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(connectionsData) });
  });

  await page.route('**/api/agents/orchestrator/connection', (route) => {
    if (route.request().method() === 'PUT') {
      putCount++;
      const body = route.request().postDataJSON();
      expect(body.provider).toBe('local_model');
      expect(body.targetVersion).toBe('v-local');
      if (putCount === 1) {
        expect(body.expectedProvider).toBe('custom_api');
        return route.fulfill({ status: 409, body: '' });
      } else {
        expect(body.expectedProvider).toBe('');
        return route.fulfill({ status: 204, body: '' });
      }
    } else {
      return route.continue();
    }
  });

  await page.goto(companyURL + '#plans');

  const sheet = page.locator('#company-sheet');
  const localModelRow = sheet.locator('tr.rm', { hasText: 'Local model' });

  await expect(sheet.getByRole('alert')).toBeVisible();

  await localModelRow.locator('.rowbtn').click();

  const assignBtn = sheet.getByRole('button', { name: 'Use for orchestrator' });
  await expect(assignBtn).toBeDisabled();
  expect(putCount).toBe(0);

  await sheet.getByRole('alert').locator('button').click();

  await expect(assignBtn).toBeEnabled();

  await assignBtn.click();

  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Local model');
  await expect(dialog).toContainText('model-for-review');
  await page.keyboard.press('Escape');
  expect(putCount).toBe(0);

  await assignBtn.click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Use for orchestrator' }).click();

  await expect(sheet.getByRole('alert')).toBeVisible();
  expect(putCount).toBe(1);

  await expect.poll(() => summaryCount).toBeGreaterThanOrEqual(3);

  await assignBtn.click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Use for orchestrator' }).click();

  await expect(
    sheet.getByRole('button', { name: 'Used by orchestrator' })
  ).toBeDisabled();

  expect(putCount).toBe(2);
});

test('expired weekly limit prompts recheck', async ({ page, request, companyURL }) => {
  const basePlans = await setupCompanyAndPlans(request, companyURL);

  const pastResetsAt = Math.floor(Date.now() / 1000) - 3600;

  const plansData = {
    ...basePlans,
    connected: ['claude'],
    ready: [],
    limits: {
      claude: {
        window: 'seven_day',
        resetsAt: pastResetsAt,
      },
    },
  };

  let putCount = 0;

  await page.route('**/api/plans', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(plansData) })
  );

  await page.route('**/api/agents/orchestrator/connection', (route) => {
    if (route.request().method() === 'PUT') {
      putCount++;
      return route.fulfill({ status: 204, body: '' });
    }
    return route.continue();
  });

  await page.goto(companyURL + '#plans');

  const sheet = page.locator('#company-sheet');

  await expect(sheet).toContainText('The reset time has passed. Check model access again.');

  const claudeRow = sheet.locator('tr.rm', { hasText: 'Claude' });
  await expect(claudeRow.locator('span.bar')).toHaveCount(0);
  await expect(claudeRow).not.toContainText('100%');

  await claudeRow.locator('.rowbtn').click();

  const assignBtn = sheet.getByRole('button', { name: 'Use for orchestrator' });
  await expect(assignBtn).toBeDisabled();
  expect(putCount).toBe(0);
});

test('usage tab reads only the expanded profile', async ({ page, request, companyURL }) => {
  const basePlans = await setupCompanyAndPlans(request, companyURL);

  const plansData = {
    ...basePlans,
    connected: ['local_model'],
    ready: ['local_model'],
  };

  let usageCallCount = 0;

  await page.route('**/api/plans', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(plansData) })
  );

  await page.route('**/api/team/connections/local_model/usage', (route) => {
    usageCallCount++;
    if (usageCallCount === 1) {
      return route.fulfill({ status: 500, body: '' });
    }
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ total: 45, days: { '2026-12-10': 45 }, models: { 'orbit-test': 45 } }),
    });
  });

  await page.goto(companyURL + '#plans');

  const sheet = page.locator('#company-sheet');
  const localModelRow = sheet.locator('tr.rm', { hasText: 'Local model' });

  await localModelRow.locator('.rowbtn').click();

  expect(usageCallCount).toBe(0);

  await sheet.getByRole('tab', { name: 'Usage' }).click();

  await expect(sheet.getByRole('button', { name: 'Retry' })).toBeVisible();

  await sheet.getByRole('button', { name: 'Retry' }).click();

  await expect(sheet).toContainText('orbit-test');
  expect(usageCallCount).toBe(2);

  await sheet.getByRole('tab', { name: 'Machines' }).click();

  await expect(sheet).not.toContainText('orbit-test');

  await sheet.getByRole('tab', { name: 'Settings' }).click();

  await expect(sheet.getByRole('tabpanel').getByRole('heading', { name: 'Account' })).toBeVisible();

  await sheet.getByRole('button', { name: 'Edit connection' }).click();

  await expect(sheet.locator('#model-providers input:checked')).toHaveValue('local_model');
  expect(usageCallCount).toBe(2);
});

test('direct subscriptions entry waits for visible chat', async ({ page, request, companyURL }) => {
  await setupCompanyAndPlans(request, companyURL);

  let chatRequestCount = 0;
  page.on('request', (req) => {
    if (req.url().includes('/api/orchestrator')) {
      chatRequestCount++;
    }
  });

  await page.goto(companyURL + '#plans');
  await expect(page.locator('#company-sheet .head-actions')).toBeVisible();

  expect(chatRequestCount).toBe(0);

  const responsePromise = page.waitForResponse(
    (resp) => resp.url().includes('/api/orchestrator') && resp.request().method() === 'GET'
  );

  await page.locator('#map-home').click();

  const response = await responsePromise;
  expect(response.ok()).toBeTruthy();

  await expect(page.locator('#agent-window')).toBeVisible();
});

test('Confirm the selected audience', async ({ page, request, companyURL }) => {
  const basePlans = await setupCompanyAndPlans(request, companyURL);

  await page.route('**/api/plans', route => route.fulfill({json:{...basePlans,connected:['local_model'],ready:['local_model']}}));

  let putCount = 0;
  const putBodies = [];

  await page.route('**/api/team/connections', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ assignments: {}, audiences: putCount ? {local_model: {mode:'company'}} : {}, departments: [{ id: 'design', name: 'Design' }] }),
    })
  );

  await page.route('**/api/team/connections/local_model/access', (route) => {
    if (route.request().method() === 'PUT') {
      putCount++;
      putBodies.push(route.request().postDataJSON());
      return route.fulfill({ status: 204, body: '' });
    }
    return route.continue();
  });

  await page.goto(companyURL + '#plans');

  const sheet = page.locator('#company-sheet');
  const localModelRow = sheet.locator('tr.rm', { hasText: 'Local model' });

  await localModelRow.locator('.rowbtn').click();

  await sheet.getByRole('tab', { name: 'Settings' }).click();

  const companyRadio = sheet.locator('.connection-access input[type=radio][value=company]');
  await companyRadio.evaluate(el => el.scrollIntoView({ block: 'center', behavior: 'instant' }));

  const geometry = () => sheet.evaluate(s => {
    const input = s.querySelector('.connection-access input[type=radio][value=company]');
    return { scrollTop: s.scrollTop, inputTop: input.getBoundingClientRect().top };
  });

  const before = await geometry();

  await sheet.locator('.connection-access input[type=radio][value=departments]').check();

  await companyRadio.check();

  const after = await geometry();
  expect(Math.abs(after.scrollTop - before.scrollTop)).toBeLessThanOrEqual(2);
  expect(Math.abs(after.inputTop - before.inputTop)).toBeLessThanOrEqual(2);

  await sheet.getByRole('button', { name: 'Save' }).click();

  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Whole company');

  const colorInfo = await dialog.getByRole('button', { name: 'Save' }).evaluate(btn => {
    const actualColor = getComputedStyle(btn).color;
    const probe = btn.ownerDocument.createElement('span');
    probe.style.color = 'var(--on-btn)';
    btn.appendChild(probe);
    const expectedColor = getComputedStyle(probe).color;
    probe.remove();
    const actualBg = getComputedStyle(btn).backgroundColor;
    return { actualColor, expectedColor, actualBg };
  });
  expect(colorInfo.actualColor).toBe(colorInfo.expectedColor);
  expect(colorInfo.actualBg).not.toBe(colorInfo.actualColor);

  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  expect(putCount).toBe(0);

  const atSave = await geometry();

  await sheet.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Save' }).click();

  await expect.poll(() => putCount).toBe(1);

  await expect(putBodies[0]).toEqual({ mode: 'company' });
  await expect(companyRadio).toBeEnabled();
  await expect(companyRadio).toBeChecked();

  const restored = await geometry();
  expect(Math.abs(restored.scrollTop - atSave.scrollTop)).toBeLessThanOrEqual(2);
  expect(Math.abs(restored.inputTop - atSave.inputTop)).toBeLessThanOrEqual(2);
});

test('chat profile confirmation', async ({ page, request, companyURL }) => {
  await setupCompanyAndPlans(request, companyURL);

  let chosen = 'custom_api';
  let putCount = 0;

  await page.route('**/api/orchestrator', (route) => {
    if (route.request().method() === 'GET') {
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          turns: [],
          models: [{ id: 'custom_api', name: 'API' }, { id: 'local_model', name: 'Local model' }],
          selectedProvider: chosen,
          endpointChoices: { local_model: { model: 'model-for-review', version: 'v-local' } },
        }),
      });
    }
    return route.continue();
  });

  await page.route('**/api/agents/orchestrator/connection', (route) => {
    if (route.request().method() === 'PUT') {
      const body = route.request().postDataJSON();
      expect(body.provider).toBe('local_model');
      expect(body.expectedProvider).toBe('custom_api');
      expect(body.targetVersion).toBe('v-local');
      chosen = 'local_model';
      putCount++;
      return route.fulfill({ status: 204, body: '' });
    }
    return route.continue();
  });

  await page.goto(companyURL);

  const card = page.locator('#agent-window [data-panel="card"]');
  await card.click();

  await page.setViewportSize({ width: 320, height: 900 });
  await page.evaluate(() => document.fonts.ready);
  const modelCard = page.locator('.model-card');
  await expect(modelCard).toBeVisible();
  const overflow = await modelCard.evaluate(el => el.scrollWidth - el.clientWidth);
  expect(overflow).toBeLessThanOrEqual(1);

  const modelSelect = page.locator('#agent-model');
  await modelSelect.selectOption('local_model');

  const dialog = page.locator('dialog.connection-confirm[open]');
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('[data-cancel]')).toBeFocused();

  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(modelSelect).toBeVisible();
  expect(putCount).toBe(0);

  await modelSelect.selectOption('local_model');
  await expect(dialog).toBeVisible();
  await dialog.locator('[data-cancel]').click();
  await expect(dialog).toBeHidden();
  expect(putCount).toBe(0);

  await modelSelect.selectOption('local_model');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Local model');
  await expect(dialog).toContainText('model-for-review');
  await expect(dialog).toContainText('API key');
  await expect(dialog).toContainText('Orchestrator');
  await dialog.locator('button:not([data-cancel])').click();
  await expect(modelSelect).toBeHidden();
  expect(putCount).toBe(1);

  await card.click();
  await expect(modelSelect).toBeVisible();
  await expect(modelSelect).toHaveValue('local_model');
});
