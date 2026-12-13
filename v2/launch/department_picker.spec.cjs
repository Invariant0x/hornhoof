const { test, expect } = require('./launch-fixture.cjs');

test('large department picker respects manual selection', async ({ page, request, companyURL }) => {
  const createRes = await request.post(companyURL + 'api/company', {
    data: { name: 'QA', world: 'cyberpunk', template: 'startup' },
  });
  expect(createRes.ok()).toBeTruthy();

  const plansRes = await request.get(companyURL + 'api/plans');
  expect(plansRes.ok()).toBeTruthy();
  const basePlans = await plansRes.json();

  const plansData = {
    ...basePlans,
    connected: ['local_model'],
    ready: ['local_model'],
  };

  const departments = Array.from({ length: 1000 }, (_, i) => ({ id: 'dept' + i, name: 'Team ' + i }));

  await page.route('**/api/plans', (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(plansData) })
  );

  await page.route('**/api/team/connections', (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        assignments: {},
        audiences: { local_model: { mode: 'owner' } },
        departments,
      }),
    })
  );

  let putCount = 0;
  await page.route('**/api/team/connections/local_model/access', (route) => {
    if (route.request().method() === 'PUT') {
      putCount++;
      return route.fulfill({ status: 204, body: '' });
    }
    return route.continue();
  });

  await page.goto(companyURL + '#plans');

  const sheet = page.locator('#company-sheet');
  const localModelRow = sheet.locator('tr.rm', { hasText: 'Local model' });

  await localModelRow.locator('.rowbtn').click();

  await sheet.getByRole('tab', { name: 'Settings' }).click();

  const access = sheet.locator('.connection-access');
  const radios = access.locator('input[type=radio]');
  await expect(radios).toHaveCount(3);

  await expect(access.locator('input[type=checkbox]')).toHaveCount(0);

  await access.locator('input[value=departments]').check();

  await sheet.locator('.department-summary').click();

  const dialog = page.locator('.department-picker');
  await expect(dialog).toBeVisible();

  const checkboxes = dialog.locator('input[type=checkbox]');
  await expect(checkboxes).toHaveCount(8);

  await dialog.locator('input[type=search]').fill('Team 987');

  await checkboxes.first().check();

  await dialog.getByRole('button', { name: 'Done' }).click();
  await expect(dialog).toBeHidden();

  await access.locator('input[value=company]').check();

  await sheet.locator('.department-summary').click();
  await expect(dialog).toBeVisible();

  const allBoxes = dialog.locator('input[type=checkbox]');
  const boxCount = await allBoxes.count();
  for (let i = 0; i < boxCount; i++) {
    await expect(allBoxes.nth(i)).toBeChecked();
    await expect(allBoxes.nth(i)).toBeDisabled();
  }

  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();

  await access.locator('input[value=departments]').check();

  await sheet.locator('.department-summary').click();
  await expect(dialog).toBeVisible();

  await dialog.locator('input[type=search]').fill('Team 987');

  const checkedBox = dialog.locator('input[type=checkbox]:checked');
  await expect(checkedBox).toHaveCount(1);

  await dialog.getByRole('button', { name: 'Done' }).click();
  await expect(dialog).toBeHidden();

  expect(putCount).toBe(0);

  await page.setViewportSize({ width: 390, height: 844 });

  const overflow = await sheet.evaluate((s) => s.scrollWidth > s.clientWidth);
  expect(overflow).toBe(false);
});
