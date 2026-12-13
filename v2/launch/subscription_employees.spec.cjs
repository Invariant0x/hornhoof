const {test,expect}=require('./launch-fixture.cjs');

test('employee tile opens its conversation', async ({page, companyURL}) => {
  await page.request.post(companyURL + 'api/company', {
    data: { name: 'Studio', world: 'cyberpunk', template: 'startup' }
  });

  await page.route('**/api/plans', async route => {
    const response = await route.fetch();
    const json = await response.json();
    json.connected = ['local_model'];
    json.ready = ['local_model'];
    await route.fulfill({ response, json });
  });

  await page.route('**/api/team/connections', async route => {
    await route.fulfill({
      json: {
        host: 'Desk',
        assignments: {
          local_model: [
            {
              id: 'head-operations',
              name: 'operations',
              department: 'operations',
              model: 'studio-model',
              effort: 'medium',
              busy: true
            }
          ]
        }
      }
    });
  });

  await page.goto(companyURL + '#plans');

  await page.click('#company-sheet tr.rm .rowbtn');

  const tile = page.locator('.emp-tile');
  await expect(tile).toBeVisible();

  const name = await tile.locator('.emp-r1 bdi').textContent();
  expect(name).toBeTruthy();

  await expect(tile.locator('.employee-role')).toHaveText('Head of Operations');

  await expect(tile.locator('.emp-r2 bdi')).toContainText('studio-model');
  await expect(tile.locator('.emp-r2 bdi')).toContainText('medium');

  await expect(tile.locator('.emp-dot.busy')).toBeVisible();

  const face = tile.locator('.employee-face');
  const box = await face.boundingBox();
  expect(box.width).toBeGreaterThanOrEqual(48);
  expect(box.height).toBeGreaterThanOrEqual(48);

  const overflow = await page.evaluate(() =>
    document.documentElement.scrollWidth <= document.documentElement.clientWidth
  );
  expect(overflow).toBe(true);

  await tile.locator('.emp-open').click();
  await expect(page.locator('#agent-window')).toBeVisible();
  await expect(page.locator('#agent-window')).toContainText(name);
  await expect(page.locator('#company-sheet')).toBeHidden();
});
