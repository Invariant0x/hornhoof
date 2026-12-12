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
    const connectionsData = {
      owner: 'owner',
      host: 'host',
      assignments: { [putCount > 1 ? 'local_model' : 'custom_api']: [{ id: 'orchestrator', name: 'Orchestrator' }] },
    };
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(connectionsData) });
  });

  await page.route('**/api/agents/orchestrator/connection', (route) => {
    if (route.request().method() === 'PUT') {
      putCount++;
      const body = route.request().postDataJSON();
      expect(body.provider).toBe('local_model');
      if (putCount === 1) {
        return route.fulfill({ status: 409, body: '' });
      } else {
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
  await page.keyboard.press('Escape');
  expect(putCount).toBe(0);

  await assignBtn.click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Use for orchestrator' }).click();

  await expect(sheet.getByRole('alert')).toBeVisible();
  expect(putCount).toBe(1);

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
      body: JSON.stringify({ assignments: {}, audiences: {}, departments: [{ id: 'design', name: 'Design' }] }),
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

  await sheet.locator('.connection-access input[type=radio][value=company]').check();

  await sheet.getByRole('button', { name: 'Save' }).click();

  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('Whole company');

  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  expect(putCount).toBe(0);

  await sheet.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Save' }).click();

  await expect.poll(() => putCount).toBe(1);
  expect(putBodies[0]).toEqual({ mode: 'company' });
});
