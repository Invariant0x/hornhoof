const { test, expect } = require('./launch-fixture.cjs');

test('assign local_model to orchestrator with retry on 409', async ({ page, request, companyURL }) => {
  const createRes = await request.post(companyURL + 'api/company', {
    data: { name: 'QA', world: 'cyberpunk', template: 'startup' },
  });
  expect(createRes.ok()).toBeTruthy();

  const plansRes = await request.get(companyURL + 'api/plans');
  expect(plansRes.ok()).toBeTruthy();
  const basePlans = await plansRes.json();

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

  await expect(sheet.getByRole('alert')).toBeVisible();
  expect(putCount).toBe(1);
  await assignBtn.click();

  await expect(
    sheet.getByRole('button', { name: 'Used by orchestrator' })
  ).toBeDisabled();

  expect(putCount).toBe(2);
});
